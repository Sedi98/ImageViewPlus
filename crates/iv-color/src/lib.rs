//! Colour management: embedded ICC profiles to sRGB, matrices for files that name primaries,
//! and sRGB to the monitor's profile.
//!
//! Files are converted once, at decode time (see `Decoded::colour_converted`); the monitor step
//! applies to rendered frames only, so it never reaches saved, copied or printed pixels.

mod display;
mod primaries;

pub use display::DisplayTransform;

pub use primaries::{Chromaticities, Matrix3};

use iv_core::{PixelBuffer, PixelFormat};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorError {
    /// Only 8-bit RGBA is converted; float images carry their own transfer function.
    UnsupportedFormat(PixelFormat),
    /// The profile is not an RGB profile (gray, CMYK, Lab ...).
    NotRgb,
    /// The profile could not be parsed or no transform could be built.
    Profile(String),
}

impl std::fmt::Display for ColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedFormat(p) => write!(f, "colour conversion does not support {p:?}"),
            Self::NotRgb => f.write_str("the embedded profile is not an RGB profile"),
            Self::Profile(m) => write!(f, "unusable ICC profile: {m}"),
        }
    }
}

impl std::error::Error for ColorError {}

/// The curves come from a profile's own tables, never from its `cICP` tag: for PQ that would run
/// the formula Dolby's US9077994 claims (see `iv-hdr`).
fn options() -> TransformOptions {
    TransformOptions { allow_use_cicp_transfer: false, ..Default::default() }
}

/// `buffer` converted from the ICC profile `icc` to sRGB, relative colorimetric, alpha untouched.
pub fn convert_to_srgb(buffer: &PixelBuffer, icc: &[u8]) -> Result<PixelBuffer, ColorError> {
    if buffer.format() != PixelFormat::Rgba8 {
        return Err(ColorError::UnsupportedFormat(buffer.format()));
    }
    let mut data = buffer.data().to_vec();
    convert_in_place(&mut data, icc)?;
    PixelBuffer::new(buffer.width(), buffer.height(), PixelFormat::Rgba8, data)
        .map_err(|e| ColorError::Profile(e.to_string()))
}

/// [`convert_to_srgb`] on RGBA8 bytes where they lie, so no second picture is held. A profile
/// that cannot be used leaves them untouched.
pub fn convert_in_place(rgba: &mut [u8], icc: &[u8]) -> Result<(), ColorError> {
    let source = ColorProfile::new_from_slice(icc).map_err(|e| ColorError::Profile(e.to_string()))?;
    if source.color_space != DataColorSpace::Rgb {
        return Err(ColorError::NotRgb);
    }
    let transform = source
        .create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, options())
        .map_err(|e| ColorError::Profile(e.to_string()))?;
    // the transform works pixel by pixel: bands on all cores, each through a small scratch copy
    const SCRATCH: usize = 1 << 16;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = (rgba.len() / 4).div_ceil(threads).max(SCRATCH / 4) * 4;
    std::thread::scope(|scope| {
        let workers: Vec<_> = rgba
            .chunks_mut(band)
            .map(|band| {
                let transform = &transform;
                scope.spawn(move || {
                    let mut scratch = [0u8; SCRATCH];
                    band.chunks_mut(SCRATCH).try_for_each(|piece| {
                        let from = &mut scratch[..piece.len()];
                        from.copy_from_slice(piece);
                        transform.transform(from, piece)
                    })
                })
            })
            .collect();
        workers.into_iter().try_for_each(|w| w.join().expect("a colour transform does not panic"))
    })
    .map_err(|e| ColorError::Profile(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(px: [u8; 4], n: usize) -> PixelBuffer {
        PixelBuffer::new(n as u32, 1, PixelFormat::Rgba8, px.iter().copied().cycle().take(n * 4).collect()).unwrap()
    }

    fn p3() -> Vec<u8> {
        ColorProfile::new_display_p3().encode().unwrap()
    }

    fn srgb() -> Vec<u8> {
        ColorProfile::new_srgb().encode().unwrap()
    }

    #[test]
    fn srgb_to_srgb_is_a_no_op_within_rounding() {
        let out = convert_to_srgb(&rgba([200, 100, 50, 255], 4), &srgb()).unwrap();
        for (a, b) in out.data()[..4].iter().zip([200u8, 100, 50, 255]) {
            assert!(a.abs_diff(b) <= 1, "{:?}", &out.data()[..4]);
        }
    }

    #[test]
    fn display_p3_colours_become_more_saturated_in_srgb() {
        let out = convert_to_srgb(&rgba([200, 100, 50, 255], 1), &p3()).unwrap();
        let d = out.data();
        assert!(d[0] > 200 && d[2] < 50, "red up, blue down: {d:?}");
    }

    #[test]
    fn alpha_and_size_are_kept() {
        let out = convert_to_srgb(&rgba([10, 200, 30, 77], 5), &p3()).unwrap();
        assert_eq!((out.width(), out.height()), (5, 1));
        assert!(out.data().chunks(4).all(|p| p[3] == 77));
    }

    #[test]
    fn white_and_black_survive() {
        let out = convert_to_srgb(&rgba([255, 255, 255, 255], 1), &p3()).unwrap();
        assert!(out.data()[..3].iter().all(|v| *v >= 254));
        let out = convert_to_srgb(&rgba([0, 0, 0, 255], 1), &p3()).unwrap();
        assert!(out.data()[..3].iter().all(|v| *v <= 1));
    }

    #[test]
    fn garbage_profile_is_an_error() {
        assert!(matches!(convert_to_srgb(&rgba([1, 2, 3, 255], 1), b"not an icc"), Err(ColorError::Profile(_))));
        assert!(matches!(convert_to_srgb(&rgba([1, 2, 3, 255], 1), &[]), Err(ColorError::Profile(_))));
    }

    #[test]
    fn float_buffers_are_refused() {
        let f = PixelBuffer::new(1, 1, PixelFormat::Rgba16F, vec![0; 8]).unwrap();
        assert_eq!(convert_to_srgb(&f, &srgb()), Err(ColorError::UnsupportedFormat(PixelFormat::Rgba16F)));
    }
}

#[cfg(test)]
mod cicp_tests {
    use moxcms::{CicpColorPrimaries, CicpProfile, MatrixCoefficients, TransferCharacteristics};

    use super::*;

    #[test]
    fn a_pq_cicp_tag_does_not_replace_the_profile_s_curves() {
        let mut profile = ColorProfile::new_srgb();
        profile.cicp = Some(CicpProfile {
            color_primaries: CicpColorPrimaries::Bt709,
            transfer_characteristics: TransferCharacteristics::Smpte2084,
            matrix_coefficients: MatrixCoefficients::Identity,
            full_range: true,
        });
        let icc = profile.encode().unwrap();
        assert!(ColorProfile::new_from_slice(&icc).unwrap().cicp.is_some(), "the tag is in the file");
        let mut pixel = [60, 128, 200, 255];
        convert_in_place(&mut pixel, &icc).unwrap();
        for (got, want) in pixel.iter().zip([60u8, 128, 200, 255]) {
            assert!(got.abs_diff(want) <= 1, "{pixel:?}");
        }
    }
}
