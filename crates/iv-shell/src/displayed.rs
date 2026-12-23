//! The picture as the screen shows it, in 8 bits: what the colour picker, resize, save, copy and
//! print work on when the pixels are float (HDR). It decides like the renderer does (same
//! `iv_hdr::ToneMapper`, same levels), so what comes out is what was seen. 8-bit pictures are
//! already that and pass through untouched. GPU-free.
use std::sync::Arc;
use std::thread;

use half::f16;
use iv_core::{HdrInfo, PixelBuffer, PixelFormat};
use iv_hdr::{Levels, ToneMapper, ToneOptions};
use iv_tools::color::{Rgba, pick};

use crate::viewer_shell::ViewerShell;

/// A snapshot of how one picture is shown. It stays valid when the shell moves on to another file,
/// so it can go to a worker thread or wait for a dialog.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Displayed {
    mapper: ToneMapper,
}

impl Displayed {
    /// `levels` are those of the file, as the renderer got them; unused for 8-bit pictures.
    pub(crate) fn new(hdr: HdrInfo, options: &ToneOptions, levels: Levels) -> Self {
        Self { mapper: ToneMapper::new(levels, hdr.transfer, hdr.peak_nits, options) }
    }

    /// The colour on screen at pixel `(x, y)`; `None` outside the picture.
    pub(crate) fn pixel(&self, buffer: &PixelBuffer, x: u32, y: u32) -> Option<Rgba> {
        if buffer.format() == PixelFormat::Rgba8 {
            return pick(buffer, x, y);
        }
        if x >= buffer.width() || y >= buffer.height() {
            return None;
        }
        let bpp = buffer.format().bytes_per_pixel();
        let at = (y as usize * buffer.width() as usize + x as usize) * bpp;
        let [r, g, b, a] = self.map(buffer.format(), &buffer.data()[at..at + bpp]);
        Some(Rgba { r, g, b, a })
    }

    /// The whole picture as 8-bit sRGB with straight alpha. An 8-bit one is handed back as it is.
    pub(crate) fn image(&self, buffer: &Arc<PixelBuffer>) -> Result<Arc<PixelBuffer>, String> {
        if buffer.format() == PixelFormat::Rgba8 {
            return Ok(buffer.clone());
        }
        let (width, height) = (buffer.width(), buffer.height());
        let format = buffer.format();
        let bpp = format.bytes_per_pixel();
        let pixels = width as usize * height as usize;
        let mut data = vec![0u8; pixels * 4];
        let threads = thread::available_parallelism().map_or(1, |n| n.get());
        let band = pixels.div_ceil(threads).max(1);
        thread::scope(|scope| {
            for (to, from) in data.chunks_mut(band * 4).zip(buffer.data().chunks(band * bpp)) {
                scope.spawn(move || {
                    for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.chunks_exact(bpp)) {
                        *to = self.map(format, from);
                    }
                });
            }
        });
        PixelBuffer::new(width, height, PixelFormat::Rgba8, data).map(Arc::new).map_err(|e| e.to_string())
    }

    /// One float pixel to the screen's bytes. The shader does the same (`shader.wgsl`).
    fn map(&self, format: PixelFormat, px: &[u8]) -> [u8; 4] {
        let linear: [f32; 4] = match format {
            PixelFormat::Rgba16F => std::array::from_fn(|c| f16::from_le_bytes([px[2 * c], px[2 * c + 1]]).to_f32()),
            _ => std::array::from_fn(|c| f32::from_le_bytes([px[4 * c], px[4 * c + 1], px[4 * c + 2], px[4 * c + 3]])),
        };
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let [r, g, b, a] = self.mapper.apply(linear);
        [byte(srgb(r)), byte(srgb(g)), byte(srgb(b)), byte(a)]
    }
}

/// The sRGB curve for a value in 0..=1.
fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

impl ViewerShell {
    /// How `buffer` (the shown picture or a step of its editing) is on screen.
    pub(crate) fn displayed(&mut self, buffer: &PixelBuffer) -> Displayed {
        let peak = match buffer.format() {
            PixelFormat::Rgba8 => Levels::default(),
            // measured by the load worker; only a picture handed in directly has none
            _ => *self.peak.get_or_insert_with(|| iv_render::measure_levels(buffer)),
        };
        Displayed::new(self.hdr, &self.tone(), peak)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CanvasSurface;
    use iv_hdr::{Operator, TransferFunction};
    use iv_render::ToneSettings;

    /// A row of greys and colours from dim to far above white, in half floats.
    fn ramp(values: &[[f32; 4]]) -> Arc<PixelBuffer> {
        let data = values.iter().flatten().flat_map(|&v| f16::from_f32(v).to_le_bytes()).collect();
        Arc::new(PixelBuffer::new(values.len() as u32, 1, PixelFormat::Rgba16F, data).unwrap())
    }

    const PIXELS: [[f32; 4]; 4] =
        [[0.05, 0.05, 0.05, 1.0], [0.5, 1.0, 2.0, 1.0], [4.0, 4.0, 4.0, 1.0], [1.0, 0.25, 0.0, 1.0]];

    #[test]
    fn eight_bit_pictures_are_handed_back_untouched() {
        let buffer = Arc::new(PixelBuffer::new(1, 1, PixelFormat::Rgba8, vec![1, 2, 3, 4]).unwrap());
        let shown = Displayed::new(HdrInfo::default(), &ToneOptions::default(), Levels::default());
        assert!(Arc::ptr_eq(&shown.image(&buffer).unwrap(), &buffer));
        assert_eq!(shown.pixel(&buffer, 0, 0), Some(Rgba { r: 1, g: 2, b: 3, a: 4 }));
    }

    #[test]
    fn a_whole_picture_and_one_pixel_of_it_agree() {
        let buffer = ramp(&PIXELS);
        let hdr = HdrInfo { transfer: TransferFunction::Hlg, peak_nits: 800.0 };
        let shown = Displayed::new(hdr, &ToneOptions::default(), Levels { max: 4.0, peak: 4.0 });
        let image = shown.image(&buffer).unwrap();
        assert_eq!((image.width(), image.height(), image.format()), (4, 1, PixelFormat::Rgba8));
        for (x, px) in image.data().as_chunks::<4>().0.iter().enumerate() {
            let one = shown.pixel(&buffer, x as u32, 0).unwrap();
            assert_eq!(*px, [one.r, one.g, one.b, one.a]);
        }
        assert_eq!(shown.pixel(&buffer, 4, 0), None);
        assert_eq!(shown.pixel(&buffer, 0, 1), None);
    }

    /// The brightest pixel is cut away after the peak was measured: what comes out must still be
    /// what the screen shows, which keeps the file's peak.
    #[test]
    fn it_matches_the_screen_at_the_file_s_peak() {
        let Ok(mut surface) = CanvasSurface::new() else {
            eprintln!("SKIPPED: no GPU");
            return;
        };
        let cut = ramp(&[PIXELS[0], PIXELS[1]]);
        let peak = Levels { max: 4.0, peak: 4.0 };
        for (transfer, mode) in [
            (TransferFunction::Hlg, Operator::Reinhard),
            (TransferFunction::Linear, Operator::Reinhard),
            (TransferFunction::Hlg, Operator::Filmic),
            (TransferFunction::Linear, Operator::Off),
        ] {
            let hdr = HdrInfo { transfer, peak_nits: 0.0 };
            let options = ToneOptions { operator: mode, ..ToneOptions::default() };
            surface.set_tone_mapping(Some(ToneSettings { transfer, options, content_peak_nits: 0.0 }));
            surface.set_image(cut.clone()).unwrap();
            surface.set_measured_peak(peak);
            surface.resize(2.0, 1.0, 1.0);
            surface.viewport_mut().zoom_to(1.0, None);
            let frame = surface.render().unwrap().unwrap();
            let shown = Displayed::new(hdr, &options, peak).image(&cut).unwrap();
            for (screen, ours) in frame.bgra().as_chunks::<4>().0.iter().zip(shown.data().as_chunks::<4>().0) {
                for (c, &value) in ours.iter().take(3).enumerate() {
                    assert!(screen[2 - c].abs_diff(value) <= 1, "{transfer:?} {mode:?}: {screen:?} {ours:?}");
                }
            }
        }
    }
}
