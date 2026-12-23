use crate::RenderError;
use half::f16;
use iv_core::{PixelBuffer, PixelFormat};
use iv_hdr::{LevelMeter, Levels, ToneMapper, ToneOptions, TransferFunction};
use iv_tile::{BackgroundPyramid, GUTTER, TileCache, TileGrid, TileKey, extract_tile};
use iv_view::{Rect, Viewport};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    /// Nearest at 100% and above (pixel-exact), linear when shrinking.
    #[default]
    Auto,
    Nearest,
    Linear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderStyle {
    /// Straight-alpha RGBA the area is cleared to before the image is blended over it.
    pub background: [f64; 4],
    pub filter: Filter,
}

impl Default for RenderStyle {
    fn default() -> Self {
        Self { background: [0.0, 0.0, 0.0, 1.0], filter: Filter::Auto }
    }
}

/// How float images are tone mapped to the screen. Rgba8 images ignore it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneSettings {
    /// What the linear float samples mean (plain linear, or BT.2020 from PQ/HLG).
    pub transfer: TransferFunction,
    pub options: ToneOptions,
    /// Declared peak (MaxCLL, else mastering max) in nits; 0 when the file has none.
    pub content_peak_nits: f64,
}

/// How the image is cut into GPU tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileConfig {
    /// Content edge of a tile in texels (each texture is two texels larger for the gutter).
    pub tile_size: u32,
    /// Bytes of tile textures kept resident; the tiles of the frame being drawn always stay.
    pub budget_bytes: u64,
}

impl Default for TileConfig {
    fn default() -> Self {
        Self { tile_size: 512, budget_bytes: 256 << 20 }
    }
}

/// What the last `render` and the cache did, for tests and the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderStats {
    /// Mip level the last frame drew from.
    pub level: u32,
    pub frame_tiles: u32,
    /// Tiles the last frame had to upload (cache misses).
    pub frame_uploads: u32,
    pub total_uploads: u64,
    pub resident_tiles: usize,
    pub resident_bytes: u64,
}

struct GpuTile {
    nearest: wgpu::BindGroup,
    linear: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    // kept alive for the bind groups
    _texture: wgpu::Texture,
}

struct TiledImage {
    base: Arc<PixelBuffer>,
    /// Of the base level, measured on first use.
    peak: Cell<Option<Levels>>,
    grid: TileGrid,
    /// Mip levels in use; 1 for a flat image.
    levels: u32,
    format: wgpu::TextureFormat,
    bytes_per_pixel: u64,
    pyramid: RefCell<BackgroundPyramid>,
    /// Last frame drew a finer level than wanted because the worker had not built the coarser one.
    degraded: Cell<bool>,
    cache: RefCell<TileCache<GpuTile>>,
    frame: Cell<(u32, u32, u32)>, // level, tiles, uploads
    total_uploads: Cell<u64>,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    tone_buffer: wgpu::Buffer,
    tone_group: wgpu::BindGroup,
    tone: Option<ToneSettings>,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    config: TileConfig,
    image: Option<TiledImage>,
    /// Mip levels built ahead for the next image.
    prepared: Option<BackgroundPyramid>,
}

const UNIFORM_BYTES: u64 = 48;
const TONE_BYTES: u64 = 32;

impl Renderer {
    /// `target_format` must not be sRGB: the shader writes the image's bytes as they are, and
    /// an sRGB target would encode them a second time. Pick the non-sRGB view of a swapchain.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        if target_format.remove_srgb_suffix() != target_format {
            return Err(RenderError::UnsupportedTarget(format!(
                "{target_format:?} is sRGB; use its linear-encoded twin so pixels are not encoded twice"
            )));
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("iv-image"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("iv-image"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let tone_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("iv-tone"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tone_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("iv-tone"),
            size: TONE_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&tone_buffer, 0, &[0u8; TONE_BYTES as usize]);
        let tone_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("iv-tone"),
            layout: &tone_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: tone_buffer.as_entire_binding() }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("iv-image"),
            bind_group_layouts: &[Some(&layout), Some(&tone_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("iv-image"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            pipeline,
            layout,
            tone_buffer,
            tone_group,
            tone: None,
            config: TileConfig::default(),
            nearest: sampler(wgpu::FilterMode::Nearest),
            linear: sampler(wgpu::FilterMode::Linear),
            image: None,
            prepared: None,
        })
    }

    pub fn tile_config(&self) -> TileConfig {
        self.config
    }

    /// Applies to the next `set_image`; the byte budget also applies to the current image at once.
    pub fn set_tile_config(&mut self, config: TileConfig) {
        self.config = config;
        if let Some(image) = &self.image {
            let mut cache = image.cache.borrow_mut();
            cache.set_budget(config.budget_bytes);
            cache.trim();
        }
    }

    pub fn tone_mapping(&self) -> Option<ToneSettings> {
        self.tone
    }

    /// Tone map float images on the GPU (`None` shows the samples as they are). Takes effect on
    /// the next `render`; no tile is re-uploaded, so it is cheap to change per frame.
    pub fn set_tone_mapping(&mut self, settings: Option<ToneSettings>) {
        self.tone = settings;
    }

    /// Show `buffer`. Convenience over [`set_shared_image`](Self::set_shared_image) that copies it.
    pub fn set_image(&mut self, buffer: &PixelBuffer) -> Result<(), RenderError> {
        self.set_shared_image(Arc::new(buffer.clone()))
    }

    /// Show `buffer` as a tiled mip pyramid, so it may exceed the GPU texture limit and still
    /// shrinks without aliasing. Nothing is uploaded until a frame needs it. `Rgba8` is stored as
    /// is. Float images are uploaded as half-float (`Rgba32F` is narrowed per tile, clamped to the
    /// half range) and are tone mapped when [`set_tone_mapping`](Self::set_tone_mapping) is set.
    pub fn set_shared_image(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        self.load(buffer, true)
    }

    /// Like [`set_shared_image`](Self::set_shared_image) without mip levels: for frames that are
    /// replaced too soon to be worth a pyramid. Shrunk views are aliased.
    pub fn set_flat_image(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        self.load(buffer, false)
    }

    /// Levels from [`prepare_pyramid`], used if the next image shown is the one they were made of.
    pub fn offer_pyramid(&mut self, pyramid: BackgroundPyramid) {
        self.prepared = Some(pyramid);
    }

    fn load(&mut self, buffer: Arc<PixelBuffer>, mips: bool) -> Result<(), RenderError> {
        let (format, bytes_per_pixel) = match buffer.format() {
            PixelFormat::Rgba8 => (wgpu::TextureFormat::Rgba8Unorm, 4),
            PixelFormat::Rgba16F | PixelFormat::Rgba32F => (wgpu::TextureFormat::Rgba16Float, 8),
        };
        let max_tile = self.device.limits().max_texture_dimension_2d.saturating_sub(2 * GUTTER).max(1);
        let grid = TileGrid::new(buffer.width(), buffer.height(), self.config.tile_size.clamp(1, max_tile));
        let levels = if mips { grid.level_count() } else { 1 };
        let pyramid = match self.prepared.take() {
            Some(ready) if mips && ready.is_of(&buffer) => ready,
            _ => BackgroundPyramid::spawn(buffer.clone(), levels),
        };
        self.image = Some(TiledImage {
            base: buffer.clone(),
            levels,
            peak: Cell::new(None),
            grid,
            format,
            bytes_per_pixel,
            pyramid: RefCell::new(pyramid),
            degraded: Cell::new(false),
            cache: RefCell::new(TileCache::new(self.config.budget_bytes)),
            frame: Cell::new((0, 0, 0)),
            total_uploads: Cell::new(0),
        });
        Ok(())
    }

    /// Hand over [`measure`]'s result for the current image; else the first float frame does it.
    pub fn set_measured_peak(&mut self, peak: Levels) {
        if let Some(image) = &self.image {
            image.peak.set(Some(peak));
        }
    }

    /// Whether the last frame used a finer mip level than ideal because the background build was
    /// still running. Draw again later to get the final look.
    pub fn is_degraded(&self) -> bool {
        self.image.as_ref().is_some_and(|i| i.degraded.get())
    }

    /// The last frame drew no tiles because the level it needs is still being built.
    pub fn is_waiting(&self) -> bool {
        self.is_degraded() && self.image.as_ref().is_some_and(|i| i.frame.get().1 == 0)
    }

    /// Block until the background mip build is done (tests, benchmarks).
    pub fn finish_pyramid(&self) {
        if let Some(image) = &self.image {
            image.pyramid.borrow_mut().wait();
        }
    }

    pub fn clear_image(&mut self) {
        self.image = None;
    }

    /// Size of the shown image; the viewport's bitmap size must match it.
    pub fn image_size(&self) -> Option<(u32, u32)> {
        self.image.as_ref().map(|i| i.grid.size())
    }

    pub fn stats(&self) -> Option<RenderStats> {
        let image = self.image.as_ref()?;
        let cache = image.cache.borrow();
        let (level, frame_tiles, frame_uploads) = image.frame.get();
        Some(RenderStats {
            level,
            frame_tiles,
            frame_uploads,
            total_uploads: image.total_uploads.get(),
            resident_tiles: cache.len(),
            resident_bytes: cache.used_bytes(),
        })
    }

    /// Upload `key`'s tile unless the cache has it. Returns whether it uploaded.
    fn ensure_tile(&self, image: &TiledImage, key: TileKey) -> bool {
        // the plan only names levels `best` returned, so this never blocks or misses
        let mut cache = image.cache.borrow_mut();
        if cache.touch(&key) {
            return false;
        }
        let mut data = {
            let (level, pixels) = image.pyramid.borrow_mut().best(key.level);
            debug_assert_eq!(level, key.level, "planned level was not ready");
            extract_tile(&pixels, key, &image.grid).expect("planned tiles lie inside the grid")
        };
        if image.base.format() == PixelFormat::Rgba32F {
            data.data = narrow_to_half(&data.data);
        }
        let size = wgpu::Extent3d { width: data.width, height: data.height, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("iv-tile"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: image.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            texture.as_image_copy(),
            &data.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(data.width * image.bytes_per_pixel as u32),
                rows_per_image: Some(data.height),
            },
            size,
        );
        let uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("iv-tile-params"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = |sampler: &wgpu::Sampler| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("iv-tile"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        let tile = GpuTile { nearest: group(&self.nearest), linear: group(&self.linear), uniforms, _texture: texture };
        cache.insert(key, tile, data.width as u64 * data.height as u64 * image.bytes_per_pixel);
        image.total_uploads.set(image.total_uploads.get() + 1);
        true
    }

    /// Uniform for the shader: off for Rgba8 or no settings.
    fn write_tone(&self, image: &TiledImage) {
        let mapper = match (self.tone, image.base.format()) {
            (Some(s), PixelFormat::Rgba16F | PixelFormat::Rgba32F) => {
                let levels = image.peak.get().unwrap_or_else(|| {
                    let measured = measure(&image.base);
                    image.peak.set(Some(measured));
                    measured
                });
                Some(ToneMapper::new(levels, s.transfer, s.content_peak_nits, &s.options))
            }
            _ => None,
        };
        self.queue.write_buffer(&self.tone_buffer, 0, &tone_bytes(mapper.as_ref()));
    }

    /// Draw `viewport`'s current region into `target` (`target_size` in device pixels).
    /// The viewport works in logical units; its dpi scales them to device pixels.
    pub fn render(
        &self,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        viewport: &Viewport,
        style: &RenderStyle,
    ) -> Result<(), RenderError> {
        let image = self.image.as_ref().ok_or(RenderError::NoImage)?;
        let dpi = viewport.dpi();
        let (src, dest) = (viewport.source(), viewport.target());
        let nearest = match style.filter {
            Filter::Nearest => true,
            Filter::Linear => false,
            Filter::Auto => viewport.factor() >= 1.0,
        };
        // forced nearest wants the source texels; otherwise the coarsest level with a texel per device pixel
        let wanted = if style.filter == Filter::Nearest { 0 } else { image.grid.level_for_scale(viewport.factor()).min(image.levels - 1) };
        // the worker may still be building `wanted`: draw the coarsest finished level meanwhile
        let level = image.pyramid.borrow_mut().best(wanted).0;
        // Finer tiles uploaded to stand in while the worker was behind cost as much as the whole
        // picture; drop them once the wanted level is here.
        if image.degraded.replace(level != wanted) && level == wanted {
            image.cache.borrow_mut().retain(|key| key.level >= wanted);
        }
        let plan = if target_size.0 > 0 && target_size.1 > 0 {
            let dest_px = Rect::new(dest.x * dpi, dest.y * dpi, dest.width * dpi, dest.height * dpi);
            image.grid.plan(src, dest_px, level)
        } else {
            Vec::new()
        };

        // A stand-in level too big for the cache is not worth uploading (a huge image before its
        // first mip level would be gigabytes): show the background until the build catches up.
        let tile = u64::from(self.config.tile_size + 2 * GUTTER);
        let stand_in_bytes = plan.len() as u64 * tile * tile * image.bytes_per_pixel;
        let plan = if level != wanted && stand_in_bytes > self.config.budget_bytes { Vec::new() } else { plan };

        self.write_tone(image);
        image.cache.borrow_mut().begin_frame();
        let mut uploads = 0;
        for draw in &plan {
            uploads += self.ensure_tile(image, draw.key) as u32;
            let params: [f32; 12] = [
                target_size.0 as f32,
                target_size.1 as f32,
                0.0,
                0.0,
                draw.dest.x as f32,
                draw.dest.y as f32,
                draw.dest.width as f32,
                draw.dest.height as f32,
                draw.uv[0],
                draw.uv[1],
                draw.uv[2],
                draw.uv[3],
            ];
            let bytes: Vec<u8> = params.iter().flat_map(|v| v.to_le_bytes()).collect();
            debug_assert_eq!(bytes.len() as u64, UNIFORM_BYTES);
            let cache = image.cache.borrow();
            self.queue.write_buffer(&cache.get(&draw.key).expect("just ensured").uniforms, 0, &bytes);
        }
        image.frame.set((level, plan.len() as u32, uploads));

        let cache = image.cache.borrow();
        let [r, g, b, a] = style.background;
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("iv-image") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("iv-image"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(1, &self.tone_group, &[]);
            for draw in &plan {
                let tile = cache.get(&draw.key).expect("just ensured");
                pass.set_bind_group(0, if nearest { &tile.nearest } else { &tile.linear }, &[]);
                pass.draw(0..6, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }
}

/// The shader's uniform; all zeros leaves the samples as they are.
fn tone_bytes(mapper: Option<&ToneMapper>) -> [u8; TONE_BYTES as usize] {
    let mut bytes = [0; TONE_BYTES as usize];
    if let Some(mapper) = mapper {
        for (to, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(mapper.uniform()) {
            *to = v.to_le_bytes();
        }
    }
    bytes
}

/// Build the mip levels of `buffer` on the calling thread's time, so that the first frame draws
/// from the level it wants instead of uploading the whole picture to stand in for it. `None` for a
/// picture too big to ever stand in: it loses nothing by building while it is on screen.
pub fn prepare_pyramid(buffer: &Arc<PixelBuffer>) -> Option<BackgroundPyramid> {
    let gpu_bytes_per_pixel = if buffer.format() == PixelFormat::Rgba8 { 4 } else { 8 };
    let gpu_bytes = u64::from(buffer.width()) * u64::from(buffer.height()) * gpu_bytes_per_pixel;
    (gpu_bytes <= TileConfig::default().budget_bytes).then(|| {
        let levels = TileGrid::new(buffer.width(), buffer.height(), 1).level_count();
        let mut pyramid = BackgroundPyramid::spawn(buffer.clone(), levels);
        pyramid.wait();
        pyramid
    })
}

/// How bright a float picture is; an 8-bit one has nothing above white to measure.
pub fn measure(buffer: &PixelBuffer) -> Levels {
    const PIXELS: usize = 4096;
    let mut meter = LevelMeter::new();
    let mut chunk = Vec::with_capacity(PIXELS * 4);
    let format = buffer.format();
    if format != PixelFormat::Rgba8 {
        for piece in buffer.data().chunks(PIXELS * format.bytes_per_pixel()) {
            chunk.clear();
            if format == PixelFormat::Rgba16F {
                chunk.extend(piece.as_chunks::<2>().0.iter().map(|b| f16::from_le_bytes(*b).to_f32()));
            } else {
                chunk.extend(piece.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
            }
            meter.add(&chunk);
        }
    }
    meter.finish()
}

/// f32 samples to half-float bytes; out-of-range values clamp to the largest finite half
/// instead of becoming infinity (NaN stays NaN).
fn narrow_to_half(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 2);
    for b in src.as_chunks::<4>().0 {
        let v = f32::from_le_bytes(*b);
        let v = if v.is_nan() { v } else { v.clamp(f16::MIN.to_f32(), f16::MAX.to_f32()) };
        out.extend_from_slice(&f16::from_f32(v).to_le_bytes());
    }
    out
}
