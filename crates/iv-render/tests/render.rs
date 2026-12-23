//! Headless GPU tests. Without any adapter (not even the software one) they print SKIPPED
//! and return, so run with `--nocapture` to see whether they really ran.
use iv_core::{PixelBuffer, PixelFormat};
use iv_hdr::{ToneOptions, Operator, TransferFunction, tone_map};
use iv_render::{Filter, Gpu, Offscreen, RenderError, RenderStyle, Renderer, TileConfig, ToneSettings};
use iv_view::{Fit, OVERPAN, Rect, Size, Viewport};

const BG: [u8; 4] = [10, 20, 30, 255];

fn style() -> RenderStyle {
    RenderStyle { background: [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 1.0], filter: Filter::Auto }
}

struct Rig {
    gpu: Gpu,
    renderer: Renderer,
}

fn rig() -> Option<Rig> {
    match Gpu::new_headless() {
        Ok(gpu) => {
            eprintln!("GPU adapter: {:?}", gpu.adapter_info);
            let renderer = Renderer::new(&gpu.device, &gpu.queue, Offscreen::FORMAT).unwrap();
            Some(Rig { gpu, renderer })
        }
        Err(RenderError::NoAdapter) => {
            eprintln!("SKIPPED: no GPU adapter");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Deterministic, non-repeating RGBA noise with full alpha.
fn noise(w: u32, h: u32) -> PixelBuffer {
    let mut s = 0x9E3779B9u32;
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        for c in 0..4 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push(if c == 3 { 255 } else { (s >> 24) as u8 });
        }
    }
    PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
}

fn viewport(target: (u32, u32), image: &PixelBuffer) -> Viewport {
    let mut v = Viewport::new();
    let size = Size::new(target.0 as f64, target.1 as f64);
    v.set_canvas(size, Rect::new(0.0, 0.0, size.width, size.height));
    v.set_image_size(Size::new(image.width() as f64, image.height() as f64));
    v.fit(Fit::Natural);
    v
}

/// 100%, with the visible part starting at image pixel `(x, y)`.
fn one_to_one(v: &mut Viewport, x: f64, y: f64) {
    v.zoom_to(1.0, None);
    let at = v.source();
    v.pan_by(x - at.x, y - at.y);
}

fn px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    data[i..i + 4].try_into().unwrap()
}

fn draw(r: &mut Rig, img: &PixelBuffer, target: (u32, u32), v: &Viewport) -> Vec<u8> {
    r.renderer.set_image(img).unwrap();
    r.renderer.finish_pyramid();
    let off = Offscreen::new(&r.gpu.device, target.0, target.1);
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, v, &style()).unwrap()
}

#[test]
fn one_to_one_is_byte_exact() {
    let Some(mut r) = rig() else { return };
    let img = noise(64, 48);
    let v = viewport((64, 48), &img);
    assert_eq!(v.factor(), 1.0);
    let out = draw(&mut r, &img, (64, 48), &v);
    assert_eq!(out, img.data(), "1:1 output differs from the source bytes");
}

#[test]
fn small_image_is_centered_on_the_background() {
    let Some(mut r) = rig() else { return };
    let img = noise(20, 10);
    let v = viewport((100, 60), &img);
    let out = draw(&mut r, &img, (100, 60), &v);
    // dest = (40, 25, 20, 10)
    for y in 0..60 {
        for x in 0..100 {
            let inside = (40..60).contains(&x) && (25..35).contains(&y);
            let want = if inside { px(img.data(), 20, x - 40, y - 25) } else { BG };
            assert_eq!(px(&out, 100, x, y), want, "at ({x},{y})");
        }
    }
}

#[test]
fn panned_one_to_one_shows_the_exact_subregion() {
    let Some(mut r) = rig() else { return };
    let img = noise(200, 100);
    let mut v = viewport((64, 48), &img);
    one_to_one(&mut v, 37.0, 21.0);
    assert_eq!((v.source().x, v.source().y), (37.0, 21.0));
    let out = draw(&mut r, &img, (64, 48), &v);
    for y in 0..48 {
        for x in 0..64 {
            assert_eq!(px(&out, 64, x, y), px(img.data(), 200, x + 37, y + 21), "at ({x},{y})");
        }
    }
}

#[test]
fn over_pan_shows_the_background_gap() {
    let Some(mut r) = rig() else { return };
    let img = noise(200, 100);
    let mut v = viewport((64, 48), &img);
    one_to_one(&mut v, 0.0, 0.0);
    v.pan_by(-1e6, 0.0); // left over-pan
    let gap = OVERPAN as u32;
    let out = draw(&mut r, &img, (64, 48), &v);
    for y in 0..48 {
        for x in 0..64 {
            let want = if x < gap { BG } else { px(img.data(), 200, x - gap, y) };
            assert_eq!(px(&out, 64, x, y), want, "at ({x},{y})");
        }
    }
}

#[test]
fn magnification_is_nearest_neighbour() {
    let Some(mut r) = rig() else { return };
    let img = noise(4, 4);
    let mut v = viewport((16, 16), &img);
    v.zoom_to(4.0, None);
    assert_eq!(v.target(), Rect::new(0.0, 0.0, 16.0, 16.0));
    let out = draw(&mut r, &img, (16, 16), &v);
    for y in 0..16 {
        for x in 0..16 {
            assert_eq!(px(&out, 16, x, y), px(img.data(), 4, x / 4, y / 4), "at ({x},{y})");
        }
    }
}

#[test]
fn zoom_at_a_cursor_draws_the_anchored_pixel_under_it() {
    let Some(mut r) = rig() else { return };
    let img = noise(100, 100);
    let mut v = viewport((40, 40), &img);
    one_to_one(&mut v, 30.0, 30.0);
    // cursor at (10, 10) is over image pixel (40, 40)
    let want = px(img.data(), 100, 40, 40);
    assert_eq!(px(&draw(&mut r, &img, (40, 40), &v), 40, 10, 10), want);
    assert!(v.zoom_to(4.0, Some(iv_view::Point::new(10.5, 10.5))));
    let out = draw(&mut r, &img, (40, 40), &v);
    // after the zoom the same image pixel covers a 4x4 block that contains the cursor
    let hit = px(&out, 40, 10, 10);
    assert_eq!(hit, want, "pixel under the cursor changed when zooming");
}

#[test]
fn shrinking_is_filtered_not_nearest() {
    let Some(mut r) = rig() else { return };
    // 2x2 (black | white columns) shrunk to one pixel blends to grey with linear sampling
    let (k, w) = ([0, 0, 0, 255], [255, 255, 255, 255]);
    let data = [k, w, k, w].concat();
    let img = PixelBuffer::new(2, 2, PixelFormat::Rgba8, data).unwrap();
    let mut v = viewport((1, 1), &img);
    v.zoom_to(0.5, None);
    let out = draw(&mut r, &img, (1, 1), &v);
    assert!((120..=135).contains(&out[0]), "expected grey, got {}", out[0]);
    // forced nearest picks one texel
    let off = Offscreen::new(&r.gpu.device, 1, 1);
    let nearest = RenderStyle { filter: Filter::Nearest, ..style() };
    let out = off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &nearest).unwrap();
    assert!(out[0] == 0 || out[0] == 255, "got {}", out[0]);
}

#[test]
fn alpha_is_blended_over_the_background() {
    let Some(mut r) = rig() else { return };
    // transparent, opaque, half
    let data = vec![255, 0, 0, 0, 255, 0, 0, 255, 255, 255, 255, 128];
    let img = PixelBuffer::new(3, 1, PixelFormat::Rgba8, data).unwrap();
    let v = viewport((3, 1), &img);
    let out = draw(&mut r, &img, (3, 1), &v);
    assert_eq!(px(&out, 3, 0, 0)[..3], BG[..3]);
    assert_eq!(px(&out, 3, 1, 0)[..3], [255, 0, 0]);
    let mid = px(&out, 3, 2, 0);
    // 255 * 0.5 + bg * 0.5, within rounding
    for (c, b) in mid[..3].iter().zip(BG) {
        let want = 255.0 * 128.0 / 255.0 + b as f64 * (1.0 - 128.0 / 255.0);
        assert!((*c as f64 - want).abs() <= 2.0, "{c} vs {want}");
    }
}

#[test]
fn half_float_images_render() {
    let Some(mut r) = rig() else { return };
    // f16: 1.0 = 0x3C00, 0.5 = 0x3800, 0.0 = 0
    let px16 = |v: u16| v.to_le_bytes();
    let mut data = Vec::new();
    for c in [0x3C00u16, 0x3800, 0x0000, 0x3C00] {
        data.extend_from_slice(&px16(c));
    }
    let img = PixelBuffer::new(1, 1, PixelFormat::Rgba16F, data).unwrap();
    let v = viewport((1, 1), &img);
    let out = draw(&mut r, &img, (1, 1), &v);
    assert_eq!(out[0], 255);
    assert!((127..=128).contains(&out[1]), "{}", out[1]);
    assert_eq!(out[2], 0);
}

#[test]
fn refuses_an_srgb_target() {
    let Some(r) = rig() else { return };
    // sRGB targets would double-encode
    let srgb = Renderer::new(&r.gpu.device, &r.gpu.queue, wgpu_srgb());
    assert!(matches!(srgb, Err(RenderError::UnsupportedTarget(_))));
}

#[test]
fn render_without_an_image_is_an_error() {
    let Some(r) = rig() else { return };
    let off = Offscreen::new(&r.gpu.device, 2, 2);
    let v = Viewport::new();
    let e = off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style());
    assert!(matches!(e, Err(RenderError::NoImage)));
}

fn wgpu_srgb() -> iv_render::wgpu::TextureFormat {
    iv_render::wgpu::TextureFormat::Rgba8UnormSrgb
}

// ---- tiles, mips, cache ----

fn tiled(r: &mut Rig, tile_size: u32, budget_bytes: u64) {
    r.renderer.set_tile_config(TileConfig { tile_size, budget_bytes });
}

#[test]
fn multi_tile_one_to_one_is_byte_exact_across_seams() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 64, u64::MAX);
    let img = noise(200, 150); // 4 x 3 tiles, ragged on the right and bottom
    let v = viewport((200, 150), &img);
    assert_eq!(v.factor(), 1.0);
    let out = draw(&mut r, &img, (200, 150), &v);
    assert_eq!(out, img.data(), "tile seams changed pixels");
    assert_eq!(r.renderer.stats().unwrap().frame_tiles, 12);
}

#[test]
fn panned_multi_tile_view_matches_the_subregion() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 32, u64::MAX);
    let img = noise(300, 200);
    let mut v = viewport((100, 70), &img);
    one_to_one(&mut v, 45.0, 33.0); // starts mid-tile
    let out = draw(&mut r, &img, (100, 70), &v);
    for y in 0..70 {
        for x in 0..100 {
            assert_eq!(px(&out, 100, x, y), px(img.data(), 300, x + 45, y + 33), "at ({x},{y})");
        }
    }
}

#[test]
fn magnified_multi_tile_view_is_still_nearest() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 8, u64::MAX);
    let img = noise(20, 20);
    let mut v = viewport((80, 80), &img);
    v.zoom_to(4.0, None);
    let out = draw(&mut r, &img, (80, 80), &v);
    for y in 0..80 {
        for x in 0..80 {
            assert_eq!(px(&out, 80, x, y), px(img.data(), 20, x / 4, y / 4), "at ({x},{y})");
        }
    }
}

#[test]
fn shrinking_a_tiled_flat_image_shows_no_seams() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 64, u64::MAX);
    let data = [90u8, 160, 30, 255].repeat(500 * 400);
    let img = PixelBuffer::new(500, 400, PixelFormat::Rgba8, data).unwrap();
    let mut v = viewport((100, 80), &img);
    v.zoom_to(0.2, None);
    let out = draw(&mut r, &img, (100, 80), &v);
    for y in 0..80 {
        for x in 0..100 {
            let p = px(&out, 100, x, y);
            for (c, w) in p.iter().zip([90u8, 160, 30, 255]) {
                assert!((*c as i32 - w as i32).abs() <= 1, "seam at ({x},{y}): {p:?}");
            }
        }
    }
}

#[test]
fn strong_shrink_uses_a_mip_level_instead_of_aliasing() {
    let Some(mut r) = rig() else { return };
    // 1-pixel checkerboard shrunk 32x: plain bilinear would show black/white; the mip is grey
    let mut data = Vec::new();
    for y in 0..512u32 {
        for x in 0..512u32 {
            let v = if (x + y) % 2 == 0 { 0 } else { 255 };
            data.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let img = PixelBuffer::new(512, 512, PixelFormat::Rgba8, data).unwrap();
    let mut v = viewport((16, 16), &img);
    v.zoom_to(1.0 / 32.0, None);
    let out = draw(&mut r, &img, (16, 16), &v);
    assert_eq!(r.renderer.stats().unwrap().level, 5);
    for y in 0..16 {
        for x in 0..16 {
            let c = px(&out, 16, x, y)[0];
            assert!((120..=135).contains(&c), "aliased {c} at ({x},{y})");
        }
    }
}

#[test]
fn image_wider_than_the_gpu_texture_limit_renders() {
    let Some(mut r) = rig() else { return };
    let max = r.gpu.device.limits().max_texture_dimension_2d;
    let w = max + 700;
    let mut data = Vec::with_capacity(w as usize * 2 * 4);
    for y in 0..2u32 {
        for x in 0..w {
            data.extend_from_slice(&[(x % 251) as u8, (x / 251 % 251) as u8, y as u8 * 100, 255]);
        }
    }
    let img = PixelBuffer::new(w, 2, PixelFormat::Rgba8, data).unwrap();
    let mut v = viewport((64, 2), &img);
    one_to_one(&mut v, (w - 64) as f64, 0.0); // far right edge
    assert_eq!(v.source().x, (w - 64) as f64);
    let out = draw(&mut r, &img, (64, 2), &v);
    for y in 0..2 {
        for x in 0..64 {
            assert_eq!(px(&out, 64, x, y), px(img.data(), w, x + w - 64, y), "at ({x},{y})");
        }
    }
}

#[test]
fn second_frame_reuses_cached_tiles_and_a_pan_uploads_only_new_ones() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 64, u64::MAX);
    let img = noise(256, 64);
    let mut v = viewport((64, 64), &img);
    one_to_one(&mut v, 0.0, 0.0);
    draw(&mut r, &img, (64, 64), &v);
    let s = r.renderer.stats().unwrap();
    assert_eq!((s.frame_tiles, s.frame_uploads), (1, 1));
    let off = Offscreen::new(&r.gpu.device, 64, 64);
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
    assert_eq!(r.renderer.stats().unwrap().frame_uploads, 0, "unchanged view must not upload");
    v.pan_by(64.0, 0.0);
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
    let s = r.renderer.stats().unwrap();
    assert_eq!((s.frame_tiles, s.frame_uploads, s.total_uploads, s.resident_tiles), (1, 1, 2, 2));
}

#[test]
fn a_small_budget_evicts_old_tiles_but_keeps_the_frame_correct() {
    let Some(mut r) = rig() else { return };
    // one 66x66 RGBA8 tile is 17_424 bytes; allow barely more than one
    tiled(&mut r, 64, 20_000);
    let img = noise(256, 64);
    r.renderer.set_image(&img).unwrap(); // once: draw() would reset the cache
    r.renderer.finish_pyramid();
    let off = Offscreen::new(&r.gpu.device, 64, 64);
    let mut v = viewport((64, 64), &img);
    one_to_one(&mut v, 0.0, 0.0);
    let mut at = 0.0;
    for x in [0.0, 64.0, 128.0, 192.0, 0.0] {
        v.pan_by(x - at, 0.0);
        at = x;
        assert_eq!(v.source().x, x);
        let out = off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
        for y in 0..64 {
            for xx in 0..64 {
                assert_eq!(px(&out, 64, xx, y), px(img.data(), 256, xx + x as u32, y), "pan {x} at ({xx},{y})");
            }
        }
        assert_eq!(r.renderer.stats().unwrap().resident_tiles, 1);
    }
    // the first tile was evicted and had to come back
    assert_eq!(r.renderer.stats().unwrap().total_uploads, 5);
    // a frame bigger than the budget still draws completely, then the cache shrinks back
    let v = viewport((256, 64), &img);
    let off = Offscreen::new(&r.gpu.device, 256, 64);
    let out = off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
    assert_eq!(out, img.data());
    assert_eq!(r.renderer.stats().unwrap().resident_tiles, 4);
}

#[test]
fn half_float_tiles_and_mips_render() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 2, u64::MAX);
    // 4x4 of half-float 0.5 grey, shrunk 4x: stays 0.5 (128) across tiles and levels
    let mut d = Vec::new();
    for _ in 0..16 {
        for c in [0x3800u16, 0x3800, 0x3800, 0x3C00] {
            d.extend_from_slice(&c.to_le_bytes());
        }
    }
    let img = PixelBuffer::new(4, 4, PixelFormat::Rgba16F, d).unwrap();
    let mut v = viewport((1, 1), &img);
    v.zoom_to(0.25, None);
    let out = draw(&mut r, &img, (1, 1), &v);
    assert!((127..=128).contains(&out[0]), "{}", out[0]);
}

// ---- GPU tone mapping against the iv-hdr CPU reference ----

fn half_image(pixels: &[[f32; 4]]) -> PixelBuffer {
    let mut d = Vec::new();
    for c in pixels.iter().flatten() {
        d.extend_from_slice(&half::f16::from_f32(*c).to_le_bytes());
    }
    PixelBuffer::new(pixels.len() as u32, 1, PixelFormat::Rgba16F, d).unwrap()
}

fn float_image(pixels: &[[f32; 4]]) -> PixelBuffer {
    let d = pixels.iter().flatten().flat_map(|c| c.to_le_bytes()).collect();
    PixelBuffer::new(pixels.len() as u32, 1, PixelFormat::Rgba32F, d).unwrap()
}

fn srgb_u8(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    let e = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    e * 255.0
}

/// 1:1, nearest, so every output texel is one source texel.
fn draw_exact(r: &mut Rig, img: &PixelBuffer) -> Vec<u8> {
    let target = (img.width(), img.height());
    let mut v = viewport(target, img);
    v.zoom_to(1.0, None);
    r.renderer.set_shared_image(std::sync::Arc::new(img.clone())).unwrap();
    let off = Offscreen::new(&r.gpu.device, target.0, target.1);
    let style = RenderStyle { filter: Filter::Nearest, ..style() };
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style).unwrap()
}

fn settings(transfer: TransferFunction, options: ToneOptions) -> Option<ToneSettings> {
    Some(ToneSettings { transfer, options, content_peak_nits: 0.0 })
}

const HDR_PIXELS: [[f32; 4]; 8] = [
    [8.0, 0.5, 2.0, 1.0],
    [0.25, 0.25, 0.25, 1.0],
    [0.0, 0.0, 0.0, 1.0],
    [4.0, 4.0, 4.0, 1.0],
    [1.0, 0.5, 0.125, 1.0],
    [16.0, 1.0, 0.0, 1.0],
    [0.5, 2.0, 8.0, 1.0],
    [3.0, 3.0, 3.0, 1.0],
];

fn assert_matches_cpu(r: &mut Rig, tf: TransferFunction, opts: ToneOptions, label: &str) {
    let img = half_image(&HDR_PIXELS);
    r.renderer.set_tone_mapping(settings(tf, opts));
    let out = draw_exact(r, &img);
    let flat: Vec<f32> = HDR_PIXELS.iter().flatten().copied().collect();
    let mut expected = flat.clone();
    tone_map(&mut expected, tf, 0.0, &opts);
    for (i, px) in out.as_chunks::<4>().0.iter().enumerate() {
        for c in 0..3 {
            let want = srgb_u8(expected[i * 4 + c]);
            assert!((px[c] as f32 - want).abs() <= 1.0, "{label}: pixel {i} channel {c}: gpu {} cpu {want}", px[c]);
        }
        assert_eq!(px[3], 255, "{label}: alpha");
    }
}

#[test]
fn gpu_tone_mapping_matches_the_cpu_reference_for_every_mode() {
    let Some(mut r) = rig() else { return };
    for tf in [TransferFunction::Linear, TransferFunction::Hlg] {
        for operator in [Operator::Reinhard, Operator::Filmic] {
            let opts = ToneOptions { operator, ..Default::default() };
            assert_matches_cpu(&mut r, tf, opts, &format!("{tf:?}/{operator:?}"));
        }
    }
}

#[test]
fn gpu_tone_mapping_honours_exposure_saturation_compression_and_reference_white() {
    let Some(mut r) = rig() else { return };
    let base = ToneOptions::default();
    let variants = [
        ToneOptions { exposure: 1.0, ..base },
        ToneOptions { exposure: -1.5, ..base },
        ToneOptions { saturation: 0.0, ..base },
        ToneOptions { saturation: 1.7, ..base },
        ToneOptions { compression: 0.6, ..base },
        ToneOptions { compression: 1.0, operator: Operator::Reinhard, ..base },
        ToneOptions { compression: 1.0, operator: Operator::Filmic, ..base },
        ToneOptions { white_nits: 400.0, ..base },
    ];
    for (i, o) in variants.into_iter().enumerate() {
        assert_matches_cpu(&mut r, TransferFunction::Linear, o, &format!("linear variant {i}"));
        assert_matches_cpu(&mut r, TransferFunction::Hlg, o, &format!("hlg variant {i}"));
    }
}

#[test]
fn gpu_matches_the_cpu_with_every_setting_changed_at_once() {
    let Some(mut r) = rig() else { return };
    for operator in [Operator::Reinhard, Operator::Filmic] {
        for tf in [TransferFunction::Linear, TransferFunction::Hlg] {
            for compression in [0.35, 1.0] {
                let o = ToneOptions { operator, exposure: 0.7, white_nits: 120.0, compression, saturation: 1.4 };
                assert_matches_cpu(&mut r, tf, o, &format!("{operator:?}/{tf:?}/{compression}"));
            }
        }
    }
}

#[test]
fn linear_light_without_a_curve_is_only_encoded_for_the_display() {
    let Some(mut r) = rig() else { return };
    let sdr = half_image(&[[0.5, 0.5, 0.5, 1.0], [1.0, 0.0, 0.25, 1.0]]);
    let o = ToneOptions::default();
    let none = ToneOptions { operator: Operator::Off, ..o };
    let near = |got: u8, linear: f32| (got as f32 - srgb_u8(linear)).abs() <= 1.0;
    // no settings at all: the samples as they are
    r.renderer.set_tone_mapping(None);
    assert!((127..=128).contains(&draw_exact(&mut r, &sdr)[0]));
    // SDR range content, with tone mapping on or off: no curve, only the sRGB encode
    for opts in [o, none, ToneOptions { exposure: 2.0, saturation: 0.0, ..none }] {
        r.renderer.set_tone_mapping(settings(TransferFunction::Linear, opts));
        let out = draw_exact(&mut r, &sdr);
        assert!(near(out[0], 0.5) && out[4] == 255 && out[5] == 0 && near(out[6], 0.25), "{out:?}");
    }
    // HDR range content: mode None clips at white, a curve keeps the difference
    let hdr = half_image(&[[4.0, 4.0, 4.0, 1.0], [1.0, 1.0, 1.0, 1.0]]);
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, none));
    let clipped = draw_exact(&mut r, &hdr);
    assert_eq!((clipped[0], clipped[4]), (255, 255));
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, o));
    assert!(draw_exact(&mut r, &hdr)[4] < 255);
}

#[test]
fn rec2020_with_tone_mapping_off_is_converted_to_srgb() {
    let Some(mut r) = rig() else { return };
    let none = ToneOptions { operator: Operator::Off, ..Default::default() };
    assert_matches_cpu(&mut r, TransferFunction::Hlg, none, "HLG without a curve");
    // a neutral stays neutral through the primaries matrix
    r.renderer.set_tone_mapping(settings(TransferFunction::Hlg, none));
    let out = draw_exact(&mut r, &half_image(&[[0.5, 0.5, 0.5, 1.0]]));
    assert!(out[..3].iter().all(|&c| (c as f32 - srgb_u8(0.5)).abs() <= 1.0), "{out:?}");
}

#[test]
fn eight_bit_images_ignore_tone_mapping() {
    let Some(mut r) = rig() else { return };
    let img = noise(8, 4);
    r.renderer.set_tone_mapping(None);
    let plain = draw_exact(&mut r, &img);
    r.renderer.set_tone_mapping(settings(TransferFunction::Hlg, ToneOptions::default()));
    assert_eq!(draw_exact(&mut r, &img), plain);
    assert_eq!(plain, img.data(), "still byte exact");
}

#[test]
fn changing_tone_settings_redraws_without_uploading_tiles() {
    let Some(mut r) = rig() else { return };
    let img = half_image(&HDR_PIXELS);
    r.renderer.set_shared_image(std::sync::Arc::new(img.clone())).unwrap();
    let off = Offscreen::new(&r.gpu.device, img.width(), 1);
    let mut v = viewport((img.width(), 1), &img);
    v.zoom_to(1.0, None);
    let style = RenderStyle { filter: Filter::Nearest, ..style() };
    let frame = |r: &Rig| off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style).unwrap();
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, ToneOptions::default()));
    let first = frame(&r);
    let uploads = r.renderer.stats().unwrap().total_uploads;
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, ToneOptions { exposure: 1.0, ..Default::default() }));
    let second = frame(&r);
    assert_ne!(first, second, "exposure changes the picture");
    assert_eq!(r.renderer.stats().unwrap().total_uploads, uploads, "no tile was uploaded again");
    r.renderer.set_tone_mapping(None);
    assert_ne!(frame(&r), second);
    assert_eq!(r.renderer.stats().unwrap().total_uploads, uploads);
}

#[test]
fn full_float_images_render_and_tone_map_like_half_float() {
    let Some(mut r) = rig() else { return };
    let o = ToneOptions::default();
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, o));
    let from_half = draw_exact(&mut r, &half_image(&HDR_PIXELS));
    let from_f32 = draw_exact(&mut r, &float_image(&HDR_PIXELS));
    assert_eq!(from_half, from_f32);
    // raw display
    r.renderer.set_tone_mapping(None);
    let raw = draw_exact(&mut r, &float_image(&[[0.5, 1.0, 0.0, 1.0]]));
    assert!((127..=128).contains(&raw[0]) && raw[1] == 255 && raw[2] == 0);
}

#[test]
fn values_beyond_the_half_range_clamp_instead_of_turning_to_infinity() {
    let Some(mut r) = rig() else { return };
    r.renderer.set_tone_mapping(None);
    // 1e9 would become +inf as a half; clamped it is the largest finite value, which still shows as white
    let out = draw_exact(&mut r, &float_image(&[[1.0e9, -1.0e9, 0.5, 1.0]]));
    assert_eq!((out[0], out[1]), (255, 0));
    // the tone mapped result stays a normal colour, white for a blown highlight
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, ToneOptions::default()));
    let mapped = draw_exact(&mut r, &float_image(&[[1.0e9, 1.0e9, 1.0e9, 1.0], [0.5, 0.5, 0.5, 1.0]]));
    assert_eq!(&mapped[0..3], &[255, 255, 255]);
    assert!(mapped[4] > 0 && mapped[4] < 255);
}

#[test]
fn tone_mapped_float_tiles_and_mips_stay_correct() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 2, u64::MAX);
    // 4x4 flat 2.0 (HDR range), shrunk 4x through the mip level: same result as 1x1 unshrunk
    let flat = half_image(&[[2.0, 2.0, 2.0, 1.0]]);
    let o = ToneOptions::default();
    r.renderer.set_tone_mapping(settings(TransferFunction::Linear, o));
    let one = draw_exact(&mut r, &flat);
    let big: Vec<[f32; 4]> = vec![[2.0, 2.0, 2.0, 1.0]; 16];
    let mut d = Vec::new();
    for c in big.iter().flatten() {
        d.extend_from_slice(&half::f16::from_f32(*c).to_le_bytes());
    }
    let img = PixelBuffer::new(4, 4, PixelFormat::Rgba16F, d).unwrap();
    let mut v = viewport((1, 1), &img);
    v.zoom_to(0.25, None);
    let out = draw(&mut r, &img, (1, 1), &v);
    assert!((out[0] as i32 - one[0] as i32).abs() <= 1, "{} vs {}", out[0], one[0]);
}

#[test]
fn a_stand_in_level_over_the_budget_is_not_uploaded() {
    let Some(mut r) = rig() else { return };
    tiled(&mut r, 64, 128 * 1024);
    let img = noise(2048, 2048);
    let v = viewport((128, 128), &img);
    r.renderer.set_image(&img).unwrap();
    let off = Offscreen::new(&r.gpu.device, 128, 128);
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
    // the mips may or may not be built by now; either way level 0's 1024 tiles are never sent
    let stats = r.renderer.stats().unwrap();
    assert_eq!(stats.frame_tiles == 0, r.renderer.is_degraded(), "{stats:?}");
    assert_eq!(r.renderer.is_waiting(), r.renderer.is_degraded());
    assert!(stats.total_uploads <= 9, "{stats:?}");
    r.renderer.finish_pyramid();
    off.render_to_rgba8(&r.gpu.device, &r.gpu.queue, &r.renderer, &v, &style()).unwrap();
    assert!(!r.renderer.is_degraded() && r.renderer.stats().unwrap().frame_tiles > 0);
}
