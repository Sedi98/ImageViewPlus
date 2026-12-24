//! Resampling an image to another size.
use iv_core::{Error, PixelBuffer, PixelFormat, Result, fits};

/// The resampling filters of the `image` crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Resample {
    Nearest,
    Bilinear,
    CatmullRom,
    Gaussian,
    #[default]
    Lanczos3,
}

/// Resamples an `Rgba8` buffer. Colour is weighted by alpha while filtering, so transparent
/// pixels do not bleed into the edges. Float formats are not supported yet.
pub fn resize(buffer: &PixelBuffer, width: u32, height: u32, filter: Resample) -> Result<PixelBuffer> {
    use image::{ImageBuffer, Rgba, imageops, imageops::FilterType};
    if buffer.format() != PixelFormat::Rgba8 {
        return Err(Error::Other(iv_i18n::t("tool.resize_8bit").into()));
    }
    if width == 0 || height == 0 {
        return Err(Error::Other(iv_i18n::t("tool.resize_too_small").into()));
    }
    if !fits(width, height, PixelFormat::Rgba8) {
        return Err(Error::Other(iv_i18n::tf("tool.resize_too_large", &[("width", &width), ("height", &height)])));
    }
    let mut premul = Vec::with_capacity(buffer.data().len());
    for p in buffer.data().as_chunks::<4>().0 {
        // `image` clamps float samples to 0..1, so everything is normalised first
        let a = p[3] as f32 / 255.0;
        premul.extend_from_slice(&[p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]);
    }
    let src: ImageBuffer<Rgba<f32>, Vec<f32>> =
        ImageBuffer::from_raw(buffer.width(), buffer.height(), premul).expect("length checked by PixelBuffer");
    let kind = match filter {
        Resample::Nearest => FilterType::Nearest,
        Resample::Bilinear => FilterType::Triangle,
        Resample::CatmullRom => FilterType::CatmullRom,
        Resample::Gaussian => FilterType::Gaussian,
        Resample::Lanczos3 => FilterType::Lanczos3,
    };
    let out = imageops::resize(&src, width, height, kind);
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for p in out.pixels() {
        let a = p.0[3].clamp(0.0, 1.0);
        let un = |c: f32| if a > 0.0 { (c / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        bytes.extend_from_slice(&[un(p.0[0]), un(p.0[1]), un(p.0[2]), (a * 255.0).round() as u8]);
    }
    PixelBuffer::new(width, height, PixelFormat::Rgba8, bytes)
}


#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Resample; 5] =
        [Resample::Nearest, Resample::Bilinear, Resample::CatmullRom, Resample::Gaussian, Resample::Lanczos3];

    fn image(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> PixelBuffer {
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    #[test]
    fn every_filter_keeps_a_flat_colour() {
        let src = image(8, 6, |_, _| [200, 100, 50, 255]);
        for filter in ALL {
            for (w, h) in [(3, 2), (20, 15)] {
                let out = resize(&src, w, h, filter).unwrap();
                assert_eq!((out.width(), out.height()), (w, h));
                for p in out.data().chunks(4) {
                    assert!(p.iter().zip([200, 100, 50, 255]).all(|(a, b)| a.abs_diff(b) <= 1), "{filter:?}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn transparent_pixels_do_not_bleed_their_colour() {
        let src = image(8, 8, |x, _| if x < 4 { [255, 0, 0, 255] } else { [0, 255, 0, 0] });
        for filter in ALL {
            let out = resize(&src, 3, 3, filter).unwrap();
            for p in out.data().chunks(4).filter(|p| p[3] > 8) {
                assert_eq!(p[1], 0, "{filter:?}: {p:?}");
            }
        }
    }

    #[test]
    fn float_zero_and_oversize_are_refused() {
        let src = image(2, 2, |_, _| [0; 4]);
        let float = PixelBuffer::new(1, 1, PixelFormat::Rgba16F, vec![0; 8]).unwrap();
        assert!(resize(&float, 2, 2, Resample::Nearest).is_err());
        assert!(resize(&src, 0, 2, Resample::Nearest).is_err());
        assert!(resize(&src, 2, 0, Resample::Nearest).is_err());
        assert!(resize(&src, u32::MAX, u32::MAX, Resample::Nearest).is_err());
    }
}
