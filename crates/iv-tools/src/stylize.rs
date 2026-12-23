//! The one-click looks of the Stylize tab. Each is a change of saturation (or a turn to grey) and
//! then a smooth curve per channel. Names and numbers are this project's own, chosen by hand: do not
//! fit them to another program's looks. Float samples are treated as in `enhance`.

use iv_core::{PixelBuffer, Result};

use crate::enhance::{Sharpen, luma, map};

/// One look. `Original` leaves the picture as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Original,
    Crisp,
    Amber,
    Glow,
    Toasty,
    Soft,
    Airy,
    Lagoon,
    Midnight,
    Mono,
    MonoBlue,
    MonoSepia,
    MonoHard,
    Deep,
    Matte,
    Faded,
}

/// What a filter does. `curve` says, for red, green and blue, how far black, the middle and white
/// are moved; in between it is a quadratic Bezier.
struct Recipe {
    saturation: f32,
    curve: [[f32; 3]; 3],
}

impl Recipe {
    fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let grey = luma(rgb);
        std::array::from_fn(|i| {
            let v = (grey + (rgb[i] - grey) * self.saturation).max(0.0);
            // beyond white the curve keeps the shift it has at white
            let t = v.min(1.0);
            let [black, middle, white] = self.curve[i];
            let u = 1.0 - t;
            (v + black * u * u + middle * 2.0 * t * u + white * t * t).max(0.0)
        })
    }
}

const fn recipe(saturation: f32, curve: [[f32; 3]; 3]) -> Recipe {
    Recipe { saturation, curve }
}

impl Filter {
    /// In the order they are offered, which is that of their declaration.
    pub const ALL: [Self; 16] = [
        Self::Original,
        Self::Crisp,
        Self::Amber,
        Self::Glow,
        Self::Toasty,
        Self::Soft,
        Self::Airy,
        Self::Lagoon,
        Self::Midnight,
        Self::Mono,
        Self::MonoBlue,
        Self::MonoSepia,
        Self::MonoHard,
        Self::Deep,
        Self::Matte,
        Self::Faded,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Crisp => "Crisp",
            Self::Amber => "Amber",
            Self::Glow => "Glow",
            Self::Toasty => "Toasty",
            Self::Soft => "Soft",
            Self::Airy => "Airy",
            Self::Lagoon => "Lagoon",
            Self::Midnight => "Midnight",
            Self::Mono => "Mono",
            Self::MonoBlue => "Mono Blue",
            Self::MonoSepia => "Mono Sepia",
            Self::MonoHard => "Mono Hard",
            Self::Deep => "Deep",
            Self::Matte => "Matte",
            Self::Faded => "Faded",
        }
    }

    #[rustfmt::skip]
    fn recipe(self) -> Recipe {
        match self {
            Self::Original => recipe(1.0, [[0.0; 3]; 3]),
            Self::Crisp => recipe(1.2, [[-0.08, 0.04, 0.06]; 3]),
            Self::Amber => recipe(1.1, [[0.0, 0.10, 0.05], [0.0, 0.04, 0.0], [0.0, -0.10, -0.05]]),
            Self::Glow => recipe(1.1, [[0.0, 0.20, 0.02]; 3]),
            Self::Toasty => recipe(1.15, [[-0.06, 0.12, 0.06], [-0.06, 0.03, 0.02], [-0.06, -0.08, -0.04]]),
            Self::Soft => recipe(0.9, [[0.08, 0.04, -0.04]; 3]),
            Self::Airy => recipe(1.0, [[0.02, 0.06, 0.0], [0.03, 0.10, 0.02], [0.05, 0.16, 0.05]]),
            Self::Lagoon => recipe(1.25, [[-0.08, -0.06, 0.0], [0.0, 0.06, 0.0], [0.04, 0.08, 0.0]]),
            Self::Midnight => recipe(1.0, [[-0.08, -0.16, -0.08], [-0.06, -0.10, -0.05], [0.0, 0.02, 0.02]]),
            Self::Mono => recipe(0.0, [[0.0; 3]; 3]),
            Self::MonoBlue => recipe(0.0, [[-0.04, -0.08, -0.02], [0.0, 0.0, 0.0], [0.05, 0.10, 0.03]]),
            Self::MonoSepia => recipe(0.0, [[0.05, 0.12, 0.02], [0.02, 0.04, -0.01], [-0.01, -0.08, -0.06]]),
            Self::MonoHard => recipe(0.0, [[-0.12, 0.0, 0.12]; 3]),
            Self::Deep => recipe(1.05, [[-0.08, -0.14, -0.04]; 3]),
            Self::Matte => recipe(0.85, [[0.12, 0.0, -0.06]; 3]),
            Self::Faded => recipe(0.7, [[0.12, 0.04, -0.02], [0.09, 0.01, -0.05], [0.14, 0.0, -0.10]]),
        }
    }
}

/// `buffer` in the look of `filter`. Alpha is never changed.
pub fn stylize(buffer: &PixelBuffer, filter: Filter) -> Result<PixelBuffer> {
    if filter == Filter::Original {
        return PixelBuffer::new(buffer.width(), buffer.height(), buffer.format(), buffer.data().to_vec());
    }
    let recipe = filter.recipe();
    map(buffer, Sharpen::default(), |v| v, |rgb| recipe.apply(rgb))
}

#[cfg(test)]
mod tests {
    use iv_core::PixelFormat;

    use super::*;

    fn one(pixel: [u8; 4], filter: Filter) -> [u8; 4] {
        let buffer = PixelBuffer::new(1, 1, PixelFormat::Rgba8, pixel.to_vec()).unwrap();
        stylize(&buffer, filter).unwrap().data().try_into().unwrap()
    }

    fn float(rgba: [f32; 4], filter: Filter) -> [f32; 4] {
        let data = rgba.iter().flat_map(|v| v.to_le_bytes()).collect();
        let buffer = PixelBuffer::new(1, 1, PixelFormat::Rgba32F, data).unwrap();
        let out = stylize(&buffer, filter).unwrap();
        std::array::from_fn(|i| f32::from_le_bytes(out.data()[4 * i..4 * i + 4].try_into().unwrap()))
    }

    #[test]
    fn all_is_in_declaration_order_with_distinct_names() {
        for (i, filter) in Filter::ALL.into_iter().enumerate() {
            assert_eq!(filter as usize, i);
            assert!(Filter::ALL[..i].iter().all(|f| f.name() != filter.name()));
        }
    }

    #[test]
    fn original_changes_nothing_and_no_filter_touches_alpha() {
        let pixel = [200, 90, 30, 77];
        assert_eq!(one(pixel, Filter::Original), pixel);
        for filter in &Filter::ALL[1..] {
            let out = one(pixel, *filter);
            assert_eq!(out[3], 77, "{filter:?}");
            assert_ne!(out, pixel, "{filter:?}");
        }
    }

    #[test]
    fn black_and_white_has_one_tone_and_cool_and_warm_tint_it() {
        for level in [20u8, 120, 230] {
            let pixel = [level, level, level, 255];
            let [r, g, b, _] = one(pixel, Filter::MonoHard);
            assert_eq!((r, g), (g, b));
        }
        let [r, _, b, _] = one([128, 128, 128, 255], Filter::MonoBlue);
        assert!(b > r + 5, "{r} {b}");
        let [r, _, b, _] = one([40, 40, 40, 255], Filter::MonoSepia);
        assert!(r > b);
        // colours of equal brightness but different hue come out alike
        let [a, ..] = one([255, 0, 0, 255], Filter::Mono);
        let [b, ..] = one([54, 54, 54, 255], Filter::Mono);
        assert!(a.abs_diff(b) <= 2, "{a} {b}");
    }

    #[test]
    fn a_brighter_sample_never_comes_out_darker() {
        for filter in Filter::ALL {
            let mut last = [0u8; 3];
            for level in 0..=255u8 {
                let out = one([level, level, level, 255], filter);
                for i in 0..3 {
                    assert!(out[i] >= last[i], "{filter:?} at {level}");
                    last[i] = out[i];
                }
            }
        }
    }

    #[test]
    fn float_pictures_keep_what_is_above_white_and_match_eight_bit() {
        for filter in Filter::ALL {
            let [r, g, b, a] = float([4.0, 4.0, 4.0, 0.5], filter);
            assert!(r > 1.0 && g > 1.0 && b > 1.0, "{filter:?}: {r} {g} {b}");
            assert!(r.is_finite() && a == 0.5);
        }
        // the same colour, linear and display encoded
        let linear = |v: f32| ((v + 0.055) / 1.055).powf(2.4);
        let eight = one([188, 128, 64, 255], Filter::Crisp);
        let out = float([linear(188.0 / 255.0), linear(128.0 / 255.0), linear(64.0 / 255.0), 1.0], Filter::Crisp);
        for i in 0..3 {
            let want = linear(f32::from(eight[i]) / 255.0);
            assert!((out[i] - want).abs() < 0.01, "{i}: {} {want}", out[i]);
        }
    }
}
