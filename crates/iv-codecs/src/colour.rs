//! PNG `gAMA` and `cHRM`: samples in another gamma or other primaries, brought to 8-bit sRGB.

use iv_color::{Chromaticities, Matrix3};
use iv_core::{PixelBuffer, PixelFormat, Result};
use std::io::Cursor;

/// Within this of 1/2.2 a file is taken to mean sRGB, as libpng does; converting the usual
/// `gAMA 45455` would shift almost every ordinary PNG by a shade.
const SRGB_TOLERANCE: f64 = 0.05;

fn srgb_to_linear(e: f64) -> f64 {
    if e <= 0.040_45 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) }
}

/// What a PNG says about its colours when only `gAMA` / `cHRM` say anything.
pub(crate) struct PngColour {
    /// `None`: the samples follow the sRGB curve.
    gamma: Option<f64>,
    /// `None`: sRGB primaries.
    matrix: Option<Matrix3>,
}

/// `None` when there is nothing to do, also when `cICP`, `iCCP` or `sRGB` overrides both chunks.
pub(crate) fn png_colour(bytes: &[u8]) -> Option<PngColour> {
    let reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    if info.coding_independent_code_points.is_some() || info.icc_profile.is_some() || info.srgb.is_some() {
        return None;
    }
    let gamma = info
        .gama_chunk
        .map(|g| f64::from(g.into_value()))
        .filter(|&g| g > 0.0 && (g * 2.2 - 1.0).abs() >= SRGB_TOLERANCE);
    let matrix = info.chrm_chunk.and_then(|c| {
        let point = |(x, y): (png::ScaledFloat, png::ScaledFloat)| [x.into_value(), y.into_value()];
        Chromaticities { red: point(c.red), green: point(c.green), blue: point(c.blue), white: point(c.white) }
            .to_srgb_matrix()
    });
    (gamma.is_some() || matrix.is_some()).then_some(PngColour { gamma, matrix })
}

impl PngColour {
    /// `buffer` is 8-bit RGBA; alpha is not light and stays.
    pub(crate) fn apply(&self, buffer: &PixelBuffer) -> Result<PixelBuffer> {
        let data = self.convert(buffer.data(), u8::MAX.into(), |a| a);
        PixelBuffer::new(buffer.width(), buffer.height(), PixelFormat::Rgba8, data)
    }

    /// From 16-bit RGBA samples, so that dark linear codes are not merged before the curve.
    pub(crate) fn apply_deep(&self, width: u32, height: u32, rgba: &[u16]) -> Result<PixelBuffer> {
        // the same narrowing as `image` uses
        let alpha = |a: u16| ((u32::from(a) + 128) / 257) as u8;
        let data = self.convert(rgba, u16::MAX.into(), alpha);
        PixelBuffer::new(width, height, PixelFormat::Rgba8, data)
    }

    fn convert<T: Copy + Into<usize>>(&self, rgba: &[T], max: usize, alpha: impl Fn(T) -> u8) -> Vec<u8> {
        let linear: Vec<f32> = (0..=max)
            .map(|code| {
                let e = code as f64 / max as f64;
                self.gamma.map_or_else(|| srgb_to_linear(e), |g| e.powf(1.0 / g)) as f32
            })
            .collect();
        // `steps[i]` is the linear value above which the 8-bit sRGB code is more than `i`
        let steps: [f32; 255] = std::array::from_fn(|i| srgb_to_linear((i as f64 + 0.5) / 255.0) as f32);
        let encode = |v: f32| steps.partition_point(|&step| step < v) as u8;
        let mut out = Vec::with_capacity(rgba.len());
        for px in rgba.as_chunks::<4>().0 {
            let mut rgb = [px[0], px[1], px[2]].map(|c| linear[c.into()]);
            if let Some(m) = self.matrix {
                rgb = m.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]);
            }
            out.extend_from_slice(&[encode(rgb[0]), encode(rgb[1]), encode(rgb[2]), alpha(px[3])]);
        }
        out
    }
}
