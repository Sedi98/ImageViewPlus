//! The last step before the screen: sRGB pixels into the monitor's colour space.

use std::sync::Arc;

use moxcms::{ColorProfile, DataColorSpace, Layout, Transform8BitExecutor};

use crate::ColorError;

/// Pixels converted per call of the underlying transform.
const CHUNK: usize = 4096;
/// Steps per channel of the grid that decides whether a profile changes anything.
const GRID: usize = 9;

/// A prepared sRGB → display conversion.
#[derive(Clone)]
pub struct DisplayTransform(Arc<Transform8BitExecutor>);

impl std::fmt::Debug for DisplayTransform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DisplayTransform")
    }
}

impl DisplayTransform {
    /// For the display described by the ICC profile `icc`. `Ok(None)` when the display is sRGB
    /// as far as 8 bits can tell, so that the pixels are best left alone.
    pub fn from_icc(icc: &[u8]) -> Result<Option<Self>, ColorError> {
        let display = ColorProfile::new_from_slice(icc).map_err(|e| ColorError::Profile(e.to_string()))?;
        if display.color_space != DataColorSpace::Rgb {
            return Err(ColorError::NotRgb);
        }
        let transform = ColorProfile::new_srgb()
            .create_transform_8bit(Layout::Rgba, &display, Layout::Rgba, crate::options())
            .map_err(|e| ColorError::Profile(e.to_string()))?;
        let this = Self(transform);
        Ok((!this.is_identity()?).then_some(this))
    }

    fn is_identity(&self) -> Result<bool, ColorError> {
        let level = |i: usize| (i * 255 / (GRID - 1)) as u8;
        let src: Vec<u8> = (0..GRID * GRID * GRID)
            .flat_map(|i| [level(i / (GRID * GRID)), level(i / GRID % GRID), level(i % GRID), 255])
            .collect();
        let mut out = vec![0; src.len()];
        self.0.transform(&src, &mut out).map_err(|e| ColorError::Profile(e.to_string()))?;
        Ok(src.iter().zip(&out).all(|(a, b)| a.abs_diff(*b) <= 1))
    }

    /// Converts premultiplied RGBA in place; alpha is kept. Fully transparent pixels are not
    /// touched.
    pub fn apply(&self, rgba: &mut [u8]) {
        let mut straight = [0u8; CHUNK * 4];
        let mut converted = [0u8; CHUNK * 4];
        for chunk in rgba.chunks_mut(CHUNK * 4) {
            if chunk.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
                continue;
            }
            let straight = &mut straight[..chunk.len()];
            let converted = &mut converted[..chunk.len()];
            straight.copy_from_slice(chunk);
            for p in straight.as_chunks_mut::<4>().0 {
                let a = u32::from(p[3]);
                if a != 0 && a != 255 {
                    for c in &mut p[..3] {
                        *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            // equal, whole-pixel lengths cannot be refused; if they were, the pixels stay sRGB
            if self.0.transform(straight, converted).is_err() {
                return;
            }
            for (p, q) in chunk.as_chunks_mut::<4>().0.iter_mut().zip(converted.as_chunks::<4>().0) {
                let a = u32::from(p[3]);
                match a {
                    0 => {}
                    255 => p[..3].copy_from_slice(&q[..3]),
                    _ => {
                        for c in 0..3 {
                            p[c] = ((u32::from(q[c]) * a + 127) / 255) as u8;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p3() -> DisplayTransform {
        DisplayTransform::from_icc(&ColorProfile::new_display_p3().encode().unwrap()).unwrap().unwrap()
    }

    #[test]
    fn an_srgb_display_needs_no_transform() {
        let srgb = ColorProfile::new_srgb().encode().unwrap();
        assert!(DisplayTransform::from_icc(&srgb).unwrap().is_none());
    }

    #[test]
    fn srgb_red_is_toned_down_for_a_wider_display() {
        let mut px = [255, 0, 0, 255];
        p3().apply(&mut px);
        assert!(px[0] < 240 && px[1] > 30 && px[3] == 255, "{px:?}");
    }

    #[test]
    fn premultiplied_pixels_convert_as_their_straight_colour() {
        let mut opaque = [200, 100, 50, 255];
        p3().apply(&mut opaque);
        // the same colour at alpha 128, premultiplied
        let mut half = [100, 50, 25, 128];
        p3().apply(&mut half);
        assert_eq!(half[3], 128);
        for c in 0..3 {
            let want = (u32::from(opaque[c]) * 128 + 127) / 255;
            assert!(u32::from(half[c]).abs_diff(want) <= 1, "{half:?} from {opaque:?}");
        }
    }

    #[test]
    fn transparent_pixels_and_every_chunk() {
        let mut buf = [255, 0, 0, 255].repeat(CHUNK * 2 + 3);
        buf[4..8].copy_from_slice(&[0, 0, 0, 0]);
        p3().apply(&mut buf);
        assert_eq!(&buf[4..8], &[0, 0, 0, 0]);
        assert_eq!(buf[..4], buf[buf.len() - 4..]);
        assert!(buf[0] < 240);
    }

    #[test]
    fn a_broken_profile_is_an_error() {
        assert!(matches!(DisplayTransform::from_icc(b"not an icc"), Err(ColorError::Profile(_))));
    }

    /// The profile Windows ships and assigns by default must count as sRGB.
    #[cfg(windows)]
    #[test]
    fn the_windows_srgb_profile_needs_no_transform() {
        let path = r"C:\Windows\System32\spool\drivers\color\sRGB Color Space Profile.icm";
        if let Ok(icc) = std::fs::read(path) {
            assert!(DisplayTransform::from_icc(&icc).unwrap().is_none());
        }
    }

    /// `cargo test -p iv-color --release -- --ignored --nocapture`
    #[test]
    #[ignore = "timing"]
    fn time_a_4k_frame() {
        let t = p3();
        let mut buf: Vec<u8> = (0..3840 * 2160u32).flat_map(|i| [i as u8, (i >> 8) as u8, (i >> 16) as u8, 255]).collect();
        let start = std::time::Instant::now();
        t.apply(&mut buf);
        println!("3840x2160: {:?}", start.elapsed());
    }
}
