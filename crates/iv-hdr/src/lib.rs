//! HDR tone mapping: linear light to linear BT.709 SDR in 0..=1.
//!
//! From public documents: ITU-R BT.2408 (SDR reference white), BT.2087 / BT.2407 (BT.2020 to
//! BT.709), Reinhard et al. 2002 (extended operator) and K. Narkowicz 2015 (filmic fit, CC0).
//!
//! The PQ signal (SMPTE ST 2084) and the BT.2390 curve, which works in it, are left out on
//! purpose: Dolby's patent US9077994 claims the PQ formula. Do not add them back without a licence.
//!
//! [`ToneMapper`] is the decision for one picture. It is eight numbers, which the GPU shader
//! (`iv-render/src/shader.wgsl`) reads as they are; [`ToneMapper::apply`] does the same on the CPU.

/// SDR reference white in nits (BT.2408). A linear sample of 1.0 is this bright.
pub const REFERENCE_WHITE_NITS: f32 = 203.0;

/// The brightest content a picture is taken to hold.
const MAX_PEAK_NITS: f32 = 10_000.0;
/// Largest half float: what the GPU can hold, so the CPU stops there too.
const SAMPLE_LIMIT: f32 = 65_504.0;
/// A linear picture reaching no higher than this is SDR: one 8-bit step of rounding room.
const SDR_LIMIT: f32 = 1.0 + 1.0 / 256.0;

/// The tone curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Operator {
    /// No curve and no adjustments: primaries are converted and values clipped.
    Off,
    #[default]
    Reinhard,
    Filmic,
}

/// What the linear float samples of a picture mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferFunction {
    /// BT.709 primaries, 1.0 = SDR white.
    #[default]
    Linear,
    /// Decoded from HLG: BT.2020 primaries, 1.0 = [`REFERENCE_WHITE_NITS`].
    Hlg,
}

/// The user's settings. Out-of-range values are clamped where used; non-finite ones count as
/// the default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneOptions {
    pub operator: Operator,
    /// In EV.
    pub exposure: f64,
    /// Nits shown as white before the curve; raising it darkens.
    pub white_nits: f64,
    /// 0 is the published curve; up to 1 the roll-off starts earlier.
    pub compression: f64,
    /// 0 is grey, 1 changes nothing.
    pub saturation: f64,
}

impl Default for ToneOptions {
    fn default() -> Self {
        Self {
            operator: Operator::default(),
            exposure: 0.0,
            white_nits: f64::from(REFERENCE_WHITE_NITS),
            compression: 0.0,
            saturation: 1.0,
        }
    }
}

impl ToneOptions {
    pub const EXPOSURE_RANGE: (f64, f64) = (-6.0, 6.0);
    pub const WHITE_NITS_RANGE: (f64, f64) = (50.0, 1000.0);
    pub const COMPRESSION_RANGE: (f64, f64) = (0.0, 1.0);
    pub const SATURATION_RANGE: (f64, f64) = (0.0, 2.0);
}

/// How bright a picture is, in linear units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Levels {
    /// The largest colour sample.
    pub max: f32,
    /// The brightness all but the brightest 0.01 % of the pixels stay within.
    pub peak: f32,
}

/// Histogram bins per doubling of brightness, and the doublings covered around 1.0.
const BINS_PER_STOP: f32 = 32.0;
const STOPS_BELOW: f32 = 16.0;
const BINS: usize = 32 * 32;

/// Measures [`Levels`] piece by piece, so a huge picture needs no float copy.
pub struct LevelMeter {
    max: f32,
    pixels: u64,
    histogram: [u64; BINS],
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelMeter {
    pub fn new() -> Self {
        Self { max: 0.0, pixels: 0, histogram: [0; BINS] }
    }

    /// Count whole RGBA pixels.
    pub fn add(&mut self, rgba: &[f32]) {
        for px in rgba.as_chunks::<4>().0 {
            // folding with f32::max skips NaN
            let brightest = [px[0], px[1], px[2]].into_iter().fold(0.0, f32::max).min(SAMPLE_LIMIT);
            self.max = self.max.max(brightest);
            // log2(0) is -inf, which lands in the first bin like any other very dark value
            let bin = ((brightest.log2() + STOPS_BELOW) * BINS_PER_STOP).max(0.0) as usize;
            self.histogram[bin.min(BINS - 1)] += 1;
            self.pixels += 1;
        }
    }

    pub fn finish(&self) -> Levels {
        let allowed_above = self.pixels / 10_000;
        let mut above = 0;
        let mut bin = BINS - 1;
        while bin > 0 {
            above += self.histogram[bin];
            if above > allowed_above {
                break;
            }
            bin -= 1;
        }
        let upper_edge = ((bin + 1) as f32 / BINS_PER_STOP - STOPS_BELOW).exp2();
        Levels { max: self.max, peak: upper_edge.min(self.max) }
    }
}

// Where each number sits in the uniform. What `P0..P2` hold depends on the curve.
const GAIN: usize = 0;
const P0: usize = 1; // Reinhard: peak squared. 2 and 3 are unused.
const SATURATION: usize = 4;
const COMPRESSION: usize = 5;
const CURVE: usize = 6;
const WIDE: usize = 7; // 1: BT.2020 primaries

// Values of `CURVE`. 0 is left for "not a float picture".
const CLIP: f32 = 1.0;
const REINHARD: f32 = 3.0;
const FILMIC: f32 = 4.0;

/// One picture's tone mapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneMapper {
    u: [f32; 8],
}

impl ToneMapper {
    /// `declared_peak_nits` (from the file) is preferred over the measured peak when above 0.
    pub fn new(levels: Levels, transfer: TransferFunction, declared_peak_nits: f64, options: &ToneOptions) -> Self {
        let mut u = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, CLIP, 0.0];
        u[WIDE] = if transfer == TransferFunction::Linear { 0.0 } else { 1.0 };
        let sdr = transfer == TransferFunction::Linear && levels.max <= SDR_LIMIT;
        if sdr || options.operator == Operator::Off {
            return Self { u };
        }
        let d = ToneOptions::default();
        let setting = |v: f64, default: f64, (low, high): (f64, f64)| {
            (if v.is_finite() { v } else { default }).clamp(low, high) as f32
        };
        let exposure = setting(options.exposure, d.exposure, ToneOptions::EXPOSURE_RANGE);
        let white = setting(options.white_nits, d.white_nits, ToneOptions::WHITE_NITS_RANGE);
        u[GAIN] = exposure.exp2() * REFERENCE_WHITE_NITS / white;
        u[SATURATION] = setting(options.saturation, d.saturation, ToneOptions::SATURATION_RANGE);
        u[COMPRESSION] = setting(options.compression, d.compression, ToneOptions::COMPRESSION_RANGE);

        let declared = declared_peak_nits as f32 / REFERENCE_WHITE_NITS;
        let content = if declared.is_finite() && declared > 0.0 { declared } else { levels.peak };
        // content no brighter than white needs no compression
        let peak = (content * u[GAIN]).clamp(1.0, MAX_PEAK_NITS / REFERENCE_WHITE_NITS);

        match options.operator {
            Operator::Off => {}
            Operator::Reinhard => {
                u[CURVE] = REINHARD;
                u[P0] = peak * peak;
            }
            // the fit is a fixed curve: it has no peak parameter
            Operator::Filmic => u[CURVE] = FILMIC,
        }
        Self { u }
    }

    /// The numbers the shader reads.
    pub fn uniform(&self) -> [f32; 8] {
        self.u
    }

    /// One linear pixel to linear BT.709 SDR; all four values end up in 0..=1.
    pub fn apply(&self, linear_rgba: [f32; 4]) -> [f32; 4] {
        let u = &self.u;
        let finite = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(-SAMPLE_LIMIT, SAMPLE_LIMIT) };
        let [r, g, b, a] = linear_rgba.map(finite);
        let mut rgb = [r, g, b];
        if u[WIDE] != 0.0 {
            rgb = BT2020_TO_BT709.map(|row| row[0] * r + row[1] * g + row[2] * b);
        }
        let rgb = rgb.map(|v| v.max(0.0) * u[GAIN]);
        let rgb = if u[CURVE] == REINHARD {
            // k = 1 is the published curve; a smaller k lowers everything under the peak, which
            // still maps to white, so highlights spread further apart
            let k = 1.0 - 0.5 * u[COMPRESSION];
            rgb.map(|x| (x * (k + x / u[P0]) / (1.0 + k * x)).min(1.0))
        } else if u[CURVE] == FILMIC {
            rgb.map(|x| {
                let fit = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
                mix(fit.min(1.0), x / (1.0 + x), u[COMPRESSION])
            })
        } else {
            rgb
        };
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let [r, g, b] = rgb.map(|v| mix(luma, v, u[SATURATION]).clamp(0.0, 1.0));
        [r, g, b, a.clamp(0.0, 1.0)]
    }

}

/// BT.2407: linear BT.2020 to linear BT.709, row by row.
const BT2020_TO_BT709: [[f32; 3]; 3] =
    [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Tone map a whole buffer of RGBA pixels in place.
pub fn tone_map(rgba: &mut [f32], transfer: TransferFunction, declared_peak_nits: f64, options: &ToneOptions) {
    let mut meter = LevelMeter::new();
    meter.add(rgba);
    let mapper = ToneMapper::new(meter.finish(), transfer, declared_peak_nits, options);
    for px in rgba.as_chunks_mut::<4>().0 {
        *px = mapper.apply(*px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURVES: [Operator; 2] = [Operator::Reinhard, Operator::Filmic];
    const HDR: Levels = Levels { max: 8.0, peak: 8.0 };

    fn with(operator: Operator) -> ToneOptions {
        ToneOptions { operator, ..Default::default() }
    }

    fn linear(levels: Levels, o: ToneOptions) -> ToneMapper {
        ToneMapper::new(levels, TransferFunction::Linear, 0.0, &o)
    }

    fn grey(m: &ToneMapper, v: f32) -> f32 {
        m.apply([v, v, v, 1.0])[0]
    }

    fn ramp() -> impl Iterator<Item = f32> {
        (0..=4000).map(|i| i as f32 / 200.0)
    }

    #[test]
    fn every_curve_starts_at_zero_rises_and_stays_in_range() {
        for operator in CURVES {
            for compression in [0.0, 0.3, 1.0] {
                for peak in [1.0, 1.01, 3.0, 8.0, 49.0, 500.0] {
                    let m = linear(Levels { max: 500.0, peak }, ToneOptions { compression, ..with(operator) });
                    assert_eq!(grey(&m, 0.0), 0.0, "{operator:?}");
                    let mut last = 0.0;
                    for v in ramp() {
                        let out = grey(&m, v);
                        assert!((0.0..=1.0).contains(&out), "{operator:?} {v} -> {out}");
                        assert!(out >= last - 2e-4, "{operator:?} c={compression} peak={peak}: {v} -> {out} < {last}");
                        last = out.max(last);
                    }
                }
            }
        }
    }

    #[test]
    fn the_content_peak_reaches_white() {
        let m = linear(HDR, with(Operator::Reinhard));
        assert!(grey(&m, 8.0) > 0.99, "{}", grey(&m, 8.0));
        assert!(grey(&m, 4.0) < 1.0);
    }

    #[test]
    fn filmic_is_the_published_fit() {
        let x = 0.18f32;
        let want = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
        assert!((grey(&linear(HDR, with(Operator::Filmic)), x) - want).abs() < 1e-6);
    }

    #[test]
    fn compression_holds_more_highlight_detail_and_is_continuous() {
        for operator in CURVES {
            let at = |compression, v| grey(&linear(HDR, ToneOptions { compression, ..with(operator) }), v);
            assert!(at(1.0, 6.0) < at(0.0, 6.0), "{operator:?}");
            assert!(at(1.0, 8.0) - at(1.0, 4.0) > at(0.0, 8.0) - at(0.0, 4.0), "{operator:?}");
            let mut last = at(0.0, 2.0);
            for i in 1..=100 {
                let now = at(f64::from(i) / 100.0, 2.0);
                assert!(now <= last + 1e-5 || operator == Operator::Filmic, "{operator:?} {i}");
                assert!((now - last).abs() < 0.02, "{operator:?} {i}");
                last = now;
            }
        }
    }

    #[test]
    fn exposure_of_one_stop_is_twice_the_light() {
        for operator in CURVES {
            let brighter = linear(HDR, ToneOptions { exposure: 1.0, ..with(operator) });
            let doubled = linear(Levels { max: 16.0, peak: 16.0 }, with(operator));
            for v in [0.05, 0.4, 1.0, 3.0, 7.0] {
                assert!((grey(&brighter, v) - grey(&doubled, v * 2.0)).abs() < 1e-6, "{operator:?} {v}");
            }
        }
    }

    #[test]
    fn a_higher_reference_white_darkens() {
        for operator in CURVES {
            let at = |white_nits| grey(&linear(HDR, ToneOptions { white_nits, ..with(operator) }), 0.5);
            assert!(at(80.0) > at(203.0) && at(203.0) > at(400.0), "{operator:?}");
        }
    }

    #[test]
    fn a_handful_of_blown_pixels_does_not_set_the_peak() {
        let mut meter = LevelMeter::new();
        meter.add(&[50.0, 50.0, 50.0, 1.0].repeat(10));
        meter.add(&[0.25, 0.25, 0.25, 1.0].repeat(1_000_000));
        let levels = meter.finish();
        assert_eq!(levels.max, 50.0);
        assert!((0.25..0.26).contains(&levels.peak), "{}", levels.peak);
    }

    #[test]
    fn small_black_and_empty_pictures_have_sensible_levels() {
        assert_eq!(LevelMeter::new().finish(), Levels::default());
        let mut meter = LevelMeter::new();
        meter.add(&[0.0, 0.0, 0.0, 1.0]);
        assert_eq!(meter.finish(), Levels::default());
        meter.add(&[0.5, 4.0, 0.0, 1.0]);
        assert_eq!(meter.finish(), Levels { max: 4.0, peak: 4.0 });
        // and a mapper made of nothing still works
        for operator in CURVES {
            let m = ToneMapper::new(Levels::default(), TransferFunction::Hlg, 0.0, &with(operator));
            assert!(grey(&m, 0.0) == 0.0 && grey(&m, 1.0) <= 1.0);
        }
    }

    #[test]
    fn measuring_in_pieces_is_the_same_as_at_once() {
        let pixels: Vec<f32> = (0..40_000).map(|i| (i % 977) as f32 / 90.0).collect();
        let mut whole = LevelMeter::new();
        whole.add(&pixels);
        let mut pieces = LevelMeter::new();
        for chunk in pixels.chunks(4 * 123) {
            pieces.add(chunk);
        }
        assert_eq!(whole.finish(), pieces.finish());
    }

    #[test]
    fn a_declared_peak_wins_over_the_measured_one() {
        let new = |peak, nits| {
            ToneMapper::new(Levels { max: peak, peak }, TransferFunction::Hlg, nits, &with(Operator::Reinhard))
        };
        assert_eq!(new(3.0, 1624.0), new(8.0, 0.0), "1624 nits is 8 times white");
        assert_ne!(new(3.0, 1624.0), new(3.0, 0.0));
        assert_eq!(new(3.0, f64::NAN), new(3.0, 0.0));
    }

    #[test]
    fn sdr_linear_pictures_are_shown_as_they_are() {
        let sdr = Levels { max: 1.001, peak: 1.0 };
        let wild = ToneOptions { exposure: 2.0, saturation: 0.0, compression: 1.0, ..Default::default() };
        for operator in CURVES {
            let m = linear(sdr, ToneOptions { operator, ..wild });
            assert_eq!(m.apply([0.5, 0.25, 1.0, 0.5]), [0.5, 0.25, 1.0, 0.5]);
        }
        // the same levels in HLG go through the settings
        let m = ToneMapper::new(sdr, TransferFunction::Hlg, 0.0, &wild);
        assert_ne!(grey(&m, 0.1), 0.1);
    }

    #[test]
    fn off_converts_and_clips_only() {
        let o = ToneOptions { exposure: 3.0, saturation: 0.0, ..with(Operator::Off) };
        assert_eq!(linear(HDR, o).apply([4.0, 0.5, -1.0, 2.0]), [1.0, 0.5, 0.0, 1.0]);
        let wide = ToneMapper::new(HDR, TransferFunction::Hlg, 0.0, &o);
        let red = wide.apply([0.5, 0.0, 0.0, 1.0]);
        assert!((red[0] - 0.83025).abs() < 1e-5 && red[1] == 0.0 && red[2] == 0.0, "{red:?}");
    }

    #[test]
    fn neutral_grey_stays_neutral() {
        for operator in [Operator::Off, Operator::Reinhard, Operator::Filmic] {
            for tf in [TransferFunction::Linear, TransferFunction::Hlg] {
                let m = ToneMapper::new(HDR, tf, 0.0, &ToneOptions { saturation: 2.0, ..with(operator) });
                for v in ramp() {
                    let [r, g, b, _] = m.apply([v, v, v, 1.0]);
                    assert!((r - g).abs() < 1.0 / 255.0 && (b - g).abs() < 1.0 / 255.0, "{operator:?} {v}: {r} {g} {b}");
                }
            }
        }
    }

    #[test]
    fn saturation_zero_is_grey_and_one_changes_nothing() {
        for operator in CURVES {
            let at = |saturation| linear(HDR, ToneOptions { saturation, ..with(operator) }).apply([0.6, 0.2, 0.1, 1.0]);
            let [r, g, b, _] = at(0.0);
            assert!((r - g).abs() < 1e-6 && (b - g).abs() < 1e-6);
            let same = at(1.0);
            assert!((0.2126 * same[0] + 0.7152 * same[1] + 0.0722 * same[2] - r).abs() < 1e-6);
            assert!(at(2.0)[0] > same[0] && at(2.0)[2] < same[2]);
        }
    }

    #[test]
    fn bad_settings_and_samples_stay_finite() {
        let bad = ToneOptions {
            operator: Operator::Reinhard,
            exposure: f64::NAN,
            white_nits: f64::INFINITY,
            compression: f64::NEG_INFINITY,
            saturation: f64::NAN,
        };
        assert_eq!(linear(HDR, bad), linear(HDR, ToneOptions::default()));
        let far = ToneOptions { exposure: 1e9, white_nits: -5.0, compression: 7.0, saturation: -1.0, ..bad };
        let ends = ToneOptions { exposure: 6.0, white_nits: 50.0, compression: 1.0, saturation: 0.0, ..bad };
        assert_eq!(linear(HDR, far), linear(HDR, ends));
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0, 1e30];
        for operator in [Operator::Off, Operator::Reinhard, Operator::Filmic] {
            for tf in [TransferFunction::Linear, TransferFunction::Hlg] {
                for &v in &odd {
                    let mut buffer = vec![v, 0.5, v, v, 2.0, v, 0.0, 1.0];
                    tone_map(&mut buffer, tf, 0.0, &with(operator));
                    assert!(buffer.iter().all(|c| (0.0..=1.0).contains(c)), "{operator:?} {v}: {buffer:?}");
                }
            }
        }
    }
}
