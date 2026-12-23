//! Light and colour adjustments, and the values "Auto enhance" picks. 8-bit samples are taken as
//! they are (display encoded); float samples are linear light and are worked on through the same
//! encoding, so one slider position means the same on both. Alpha is never changed.

use iv_core::{PixelBuffer, PixelFormat, Result};

/// One slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjustment {
    Brightness,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Saturation,
    Warmth,
    Tint,
    Sharpness,
}

impl Adjustment {
    /// In the order of their declaration: `ALL[a as usize] == a`.
    pub const ALL: [Self; 9] = [
        Self::Brightness,
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Saturation,
        Self::Warmth,
        Self::Tint,
        Self::Sharpness,
    ];
}

/// Every slider's position, -100..=100; all zero leaves the picture as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Adjustments([f32; 9]);

impl Adjustments {
    pub fn get(&self, which: Adjustment) -> f32 {
        self.0[which as usize]
    }

    #[must_use]
    pub fn with(mut self, which: Adjustment, value: f32) -> Self {
        self.0[which as usize] = value.clamp(-100.0, 100.0);
        self
    }

    pub fn is_identity(&self) -> bool {
        self.0 == [0.0; 9]
    }

    /// `-1..=1`.
    fn unit(&self, which: Adjustment) -> f32 {
        self.get(which) / 100.0
    }
}

/// Longer side that one pixel of sharpening radius stands for.
const PIXELS_PER_RADIUS: f32 = 1500.0;

/// `buffer` adjusted. `full_side` is the longer side of the picture `buffer` stands for: its own,
/// or larger when it is a shrunken preview, which then sharpens by a matching radius.
pub fn enhance(buffer: &PixelBuffer, adjustments: &Adjustments, full_side: u32) -> Result<PixelBuffer> {
    if adjustments.is_identity() {
        return PixelBuffer::new(buffer.width(), buffer.height(), buffer.format(), buffer.data().to_vec());
    }
    let sharpen = Sharpen { amount: adjustments.unit(Adjustment::Sharpness), full_side };
    map(buffer, sharpen, |v| tone(v, adjustments), |rgb| colour(rgb, adjustments))
}

/// How much to sharpen, `-1..=1`, and of how large a picture.
#[derive(Clone, Copy, Default)]
pub(crate) struct Sharpen {
    amount: f32,
    full_side: u32,
}

/// `buffer` with every pixel's colour put through `tone` (each channel alone) and `colour` (all
/// three), both on display encoded values. Alpha keeps its bytes.
pub(crate) fn map(
    buffer: &PixelBuffer,
    sharpen: Sharpen,
    tone: impl Fn(f32) -> f32 + Sync,
    colour: impl Fn([f32; 3]) -> [f32; 3] + Sync,
) -> Result<PixelBuffer> {
    let (w, h) = (buffer.width(), buffer.height());
    let from_linear = |[r, g, b, a]: [f32; 4]| {
        let [r, g, b] = [r, g, b].map(|c| tone(encode(c)));
        [r, g, b, a]
    };
    let data = match buffer.format() {
        PixelFormat::Rgba8 => {
            // the channel-wise steps have only 256 inputs
            let table: [f32; 256] = std::array::from_fn(|i| tone(i as f32 / 255.0));
            run::<4>(
                buffer,
                sharpen,
                &colour,
                |p| [table[p[0] as usize], table[p[1] as usize], table[p[2] as usize], f32::from(p[3]) / 255.0],
                |rgb, p| {
                    for (to, c) in p.iter_mut().zip(rgb) {
                        *to = (c.min(1.0) * 255.0 + 0.5) as u8;
                    }
                },
            )
        }
        PixelFormat::Rgba16F => run::<8>(
            buffer,
            sharpen,
            &colour,
            |p| {
                let c: [f32; 4] = std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32());
                from_linear(c)
            },
            |rgb, p| {
                for (to, c) in p.as_chunks_mut::<2>().0.iter_mut().zip(rgb) {
                    *to = half::f16::from_f32(decode(c)).to_le_bytes();
                }
            },
        ),
        PixelFormat::Rgba32F => run::<16>(
            buffer,
            sharpen,
            &colour,
            |p| {
                let c: [f32; 4] =
                    std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]));
                from_linear(c)
            },
            |rgb, p| {
                for (to, c) in p.as_chunks_mut::<4>().0.iter_mut().zip(rgb) {
                    *to = decode(c).to_le_bytes();
                }
            },
        ),
    };
    PixelBuffer::new(w, h, buffer.format(), data)
}

/// The sRGB curve, continued above 1.
fn encode(c: f32) -> f32 {
    let c = c.max(0.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

pub(crate) fn decode(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Exposure (two stops each way), brightness (bends the middle, keeps the ends) and contrast.
fn tone(mut v: f32, adjustments: &Adjustments) -> f32 {
    use Adjustment::{Brightness, Contrast, Exposure};
    v *= (adjustments.unit(Exposure) * 2.0 / 2.2).exp2();
    let bright = adjustments.unit(Brightness);
    if bright != 0.0 && v < 1.0 {
        v = v.powf((-bright).exp2());
    }
    let contrast = adjustments.unit(Contrast);
    if contrast != 0.0 {
        v = (v - 0.5) * contrast.exp2() + 0.5;
    }
    v.max(0.0)
}

pub(crate) fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The steps that mix channels: highlights and shadows, warmth and tint, saturation.
fn colour([mut r, mut g, mut b]: [f32; 3], adjustments: &Adjustments) -> [f32; 3] {
    use Adjustment::{Highlights, Saturation, Shadows, Tint, Warmth};
    let (highlights, shadows) = (adjustments.unit(Highlights), adjustments.unit(Shadows));
    if highlights != 0.0 || shadows != 0.0 {
        let l = luma([r, g, b]);
        let delta = 0.25 * (highlights * smooth(0.4, 1.0, l) + shadows * (1.0 - smooth(0.0, 0.6, l)));
        (r, g, b) = (r + delta, g + delta, b + delta);
    }
    let (warmth, tint) = (adjustments.unit(Warmth), adjustments.unit(Tint));
    r *= (1.0 + 0.2 * warmth) * (1.0 + 0.05 * tint);
    g *= 1.0 - 0.2 * tint;
    b *= (1.0 - 0.2 * warmth) * (1.0 + 0.05 * tint);
    let saturation = 1.0 + adjustments.unit(Saturation);
    let l = luma([r, g, b]);
    [r, g, b].map(|c| (l + (c - l) * saturation).max(0.0))
}

/// Read, adjust and write every pixel. `read` gives the toned colour and alpha.
fn run<const N: usize>(
    buffer: &PixelBuffer,
    Sharpen { amount, full_side }: Sharpen,
    colour: impl Fn([f32; 3]) -> [f32; 3] + Sync,
    read: impl Fn(&[u8; N]) -> [f32; 4] + Sync,
    write: impl Fn([f32; 3], &mut [u8]) + Sync,
) -> Vec<u8> {
    let (w, h) = (buffer.width() as usize, buffer.height() as usize);
    let (source, _) = buffer.data().as_chunks::<N>();
    let adjusted = |i: usize| {
        let [r, g, b, a] = read(&source[i]);
        (colour([r, g, b]), a)
    };

    // sharpening needs the neighbours: the blurred luma of the adjusted picture, by alpha
    let blurred = (amount != 0.0).then(|| {
        let mut weighted = vec![0.0f32; w * h];
        let mut alpha = vec![0.0f32; w * h];
        bands(&mut weighted, w, |first, band| {
            for (i, v) in band.iter_mut().enumerate() {
                let (rgb, a) = adjusted(first * w + i);
                *v = luma(rgb) * a.clamp(0.0, 1.0);
            }
        });
        bands(&mut alpha, w, |first, band| {
            for (i, v) in band.iter_mut().enumerate() {
                *v = read(&source[first * w + i])[3].clamp(0.0, 1.0);
            }
        });
        let full = (full_side as f32 / PIXELS_PER_RADIUS).max(1.0);
        let shrunk = w.max(h) as f32 / full_side.max(1) as f32;
        let radius = (full * shrunk).round().max(1.0) as usize;
        (blur(weighted, w, radius), blur(alpha, w, radius))
    });

    // positive sharpens by up to 1.5 times the detail, negative takes all of it away
    let gain = if amount > 0.0 { amount * 1.5 } else { amount };
    let mut data = vec![0u8; w * h * N];
    bands(&mut data, w * N, |first, band| {
        for (i, to) in band.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let i = first * w + i;
            let (mut rgb, _) = adjusted(i);
            if let Some((sum, weight)) = &blurred
                && weight[i] > 0.0
            {
                let detail = gain * (luma(rgb) - sum[i] / weight[i]);
                rgb = rgb.map(|c| (c + detail).max(0.0));
            }
            // alpha keeps its bytes
            to.copy_from_slice(&source[i]);
            write(rgb, &mut to[..N / 4 * 3]);
        }
    });
    data
}

/// Run `fill(first row, rows)` over `data`, rows of `row` items, on as many threads as cores.
fn bands<T: Send>(data: &mut [T], row: usize, fill: impl Fn(usize, &mut [T]) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = (data.len() / row).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, rows) in data.chunks_mut(band * row).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(i * band, rows));
        }
    });
}

/// Box blur of a `w` wide plane, the edge pixels repeated: running sums along the rows, then down
/// the columns, both in bands of rows.
fn blur(plane: Vec<f32>, w: usize, radius: usize) -> Vec<f32> {
    let h = plane.len() / w;
    let r = radius as isize;
    let count = (2 * r + 1) as f32;
    let mut across = vec![0.0f32; plane.len()];
    bands(&mut across, w, |first, band| {
        for (y, out) in band.chunks_mut(w).enumerate() {
            let row = &plane[(first + y) * w..][..w];
            let at = |x: isize| row[x.clamp(0, w as isize - 1) as usize];
            let mut sum: f32 = (-r..=r).map(at).sum();
            for (x, to) in (0..).zip(out) {
                *to = sum / count;
                sum += at(x + r + 1) - at(x - r);
            }
        }
    });
    let mut down = vec![0.0f32; plane.len()];
    bands(&mut down, w, |first, band| {
        let row = |y: isize| &across[y.clamp(0, h as isize - 1) as usize * w..][..w];
        let first = first as isize;
        let mut sum = vec![0.0f32; w];
        for y in first - r..=first + r {
            for (sum, v) in sum.iter_mut().zip(row(y)) {
                *sum += v;
            }
        }
        for (y, out) in (first..).zip(band.chunks_mut(w)) {
            for (((to, sum), enters), leaves) in out.iter_mut().zip(&mut sum).zip(row(y + r + 1)).zip(row(y - r)) {
                *to = *sum / count;
                *sum += enters - leaves;
            }
        }
    });
    down
}

/// Pixels looked at to choose the automatic values.
const SAMPLES: usize = 100_000;

/// Values that bring the middle tones toward the middle, stretch a flat range without clipping
/// either end, lift weak colour and take half of a colour cast away.
pub fn auto_adjustments(buffer: &PixelBuffer) -> Adjustments {
    use Adjustment::{Brightness, Contrast, Saturation, Tint, Warmth};
    let bytes = buffer.format().bytes_per_pixel();
    let count = buffer.data().len() / bytes;
    let step = count.div_ceil(SAMPLES).max(1);
    let mut lumas = Vec::new();
    let (mut sum, mut chroma) = ([0.0f32; 3], 0.0f32);
    for p in buffer.data().chunks_exact(bytes).step_by(step) {
        let [r, g, b, a]: [f32; 4] = match buffer.format() {
            PixelFormat::Rgba8 => std::array::from_fn(|i| f32::from(p[i]) / 255.0),
            PixelFormat::Rgba16F => std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32()),
            PixelFormat::Rgba32F => {
                std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]))
            }
        };
        if a <= 0.0 {
            continue;
        }
        let rgb = [r, g, b].map(|c| {
            let c = if buffer.format() == PixelFormat::Rgba8 { c } else { encode(c) };
            if c.is_finite() { c.min(1.0) } else { 1.0 }
        });
        lumas.push(luma(rgb));
        for (sum, c) in sum.iter_mut().zip(rgb) {
            *sum += c;
        }
        chroma += rgb.into_iter().fold(0.0, f32::max) - rgb.into_iter().fold(1.0, f32::min);
    }
    let none = Adjustments::default();
    if lumas.is_empty() {
        return none;
    }
    lumas.sort_by(f32::total_cmp);
    let n = lumas.len() as f32;
    let (lo, hi) = (lumas[lumas.len() / 200], lumas[lumas.len() - 1 - lumas.len() / 200]);
    let mean = lumas.iter().sum::<f32>() / n;
    // a single tone has nothing to stretch or balance
    if hi - lo < 0.05 {
        return none;
    }
    // Each value comes from the picture as it was opened, never from the picture as adjusted by
    // another: US8958638 claims computing each from the result of the one before. Keep it so.
    let middle = mean.clamp(0.05, 0.95);
    let target = middle + (0.5 - middle) * 0.5;
    let brightness = (-(target.ln() / middle.ln()).log2()).clamp(-0.3, 0.3);
    // brightness is applied first: leave room for the most it can ever move either end
    let (lo, hi) = (lo.powf(0.3_f32.exp2()), hi.powf((-0.3_f32).exp2()));
    // the largest stretch around 0.5 that keeps an end short of black and white
    let room = |from_middle: f32| if from_middle > 0.0 { (0.49 / from_middle).log2() } else { f32::MAX };
    let contrast = (0.95 / (hi - lo)).log2().min(room(0.5 - lo)).min(room(hi - 0.5)).clamp(0.0, 0.4);
    let chroma = chroma / n;
    // grey pictures stay grey
    let saturation = if chroma > 0.02 { (0.25 - chroma).clamp(0.0, 0.15) } else { 0.0 };
    let [r, g, b] = sum.map(|s| (s / n).max(0.01));
    // the slider values that would pull the mean halfway to grey
    let warmth = ((b - r) / (b + r) / 0.2 * 0.5).clamp(-0.2, 0.2);
    let tint = ((g - (r + b) / 2.0) / g / 0.25 * 0.5).clamp(-0.2, 0.2);
    // adding zero turns a rounded -0 into 0, which is how it is written
    let whole = |v: f32| (v * 100.0).round() + 0.0;
    // contrast is rounded down: rounded up it could clip after all
    none.with(Contrast, (contrast * 100.0).floor() + 0.0)
        .with(Brightness, whole(brightness))
        .with(Saturation, whole(saturation))
        .with(Warmth, whole(warmth))
        .with(Tint, whole(tint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Adjustment::*;

    fn rgba8(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> PixelBuffer {
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    fn one(pixel: [u8; 4], which: Adjustment, value: f32) -> [u8; 4] {
        let out = enhance(&rgba8(1, 1, |_, _| pixel), &Adjustments::default().with(which, value), 1).unwrap();
        out.data().try_into().unwrap()
    }

    #[test]
    fn all_is_in_declaration_order() {
        assert!(Adjustment::ALL.iter().enumerate().all(|(i, a)| *a as usize == i));
    }

    #[test]
    fn zero_changes_nothing_and_alpha_is_never_touched() {
        let buffer = rgba8(31, 7, |x, y| [x as u8 * 8, y as u8 * 30, 90, x as u8]);
        assert_eq!(enhance(&buffer, &Adjustments::default(), 31).unwrap(), buffer);
        for which in Adjustment::ALL {
            let out = enhance(&buffer, &Adjustments::default().with(which, 100.0), 31).unwrap();
            assert!(out.data().chunks(4).zip(buffer.data().chunks(4)).all(|(a, b)| a[3] == b[3]), "{which:?}");
        }
    }

    #[test]
    fn each_slider_moves_its_own_way() {
        let grey = [128, 128, 128, 255];
        assert!(one(grey, Brightness, 50.0)[0] > 128 && one(grey, Brightness, -50.0)[0] < 128);
        assert!(one(grey, Exposure, 50.0)[0] > 128 && one(grey, Exposure, -50.0)[0] < 128);
        assert!(one([200, 200, 200, 255], Contrast, 50.0)[0] > 200 && one([60, 60, 60, 255], Contrast, 50.0)[0] < 60);
        assert!(one([220, 220, 220, 255], Highlights, -100.0)[0] < 220);
        assert_eq!(one([30, 30, 30, 255], Highlights, -100.0)[0], 30, "shadows are left alone");
        assert!(one([30, 30, 30, 255], Shadows, 100.0)[0] > 30);
        let warm = one(grey, Warmth, 60.0);
        assert!(warm[0] > warm[1] && warm[1] > warm[2], "{warm:?}");
        let magenta = one(grey, Tint, 60.0);
        assert!(magenta[1] < magenta[0] && magenta[1] < magenta[2], "{magenta:?}");
        assert_eq!(one([200, 100, 50, 255], Saturation, -100.0), [118, 118, 118, 255]);
        assert_eq!(one(grey, Saturation, 100.0), grey, "grey stays grey");
        assert_eq!(one([255, 255, 255, 255], Brightness, 100.0), [255, 255, 255, 255]);
    }

    #[test]
    fn sharpness_widens_an_edge_and_softness_narrows_it() {
        let edge = rgba8(20, 4, |x, _| if x < 10 { [80, 80, 80, 255] } else { [160, 160, 160, 255] });
        let at = |value: f32, x: usize| {
            enhance(&edge, &Adjustments::default().with(Sharpness, value), 20).unwrap().data()[x * 4]
        };
        assert!(at(100.0, 9) < 80 && at(100.0, 10) > 160);
        assert!(at(-100.0, 9) > 80 && at(-100.0, 10) < 160);
        assert_eq!(at(100.0, 2), 80, "flat areas do not change");
        // a transparent neighbour does not count as an edge
        let cut = rgba8(20, 4, |x, _| if x < 10 { [80, 80, 80, 255] } else { [160, 160, 160, 0] });
        let out = enhance(&cut, &Adjustments::default().with(Sharpness, 100.0), 20).unwrap();
        assert_eq!(out.data()[9 * 4], 80);
    }

    #[test]
    fn a_shrunken_preview_sharpens_by_the_same_share_of_the_picture() {
        let edge = rgba8(400, 2, |x, _| if x < 200 { [80, 80, 80, 255] } else { [160, 160, 160, 255] });
        let touched = |full_side| {
            let out = enhance(&edge, &Adjustments::default().with(Sharpness, 100.0), full_side).unwrap();
            out.data()[..400 * 4].chunks(4).filter(|p| p[0] != 80 && p[0] != 160).count()
        };
        assert_eq!(touched(400), 2);
        // the whole picture is 6000 wide: its radius of 4 is under one preview pixel
        assert_eq!(touched(6000), 2);
    }

    #[test]
    fn float_pictures_stay_linear_and_keep_what_is_above_white() {
        for (format, bytes) in [
            (PixelFormat::Rgba16F, [4.0f32, 4.0, 4.0, 1.0].map(|v| half::f16::from_f32(v).to_le_bytes()).concat()),
            (PixelFormat::Rgba32F, [4.0f32, 4.0, 4.0, 1.0].map(f32::to_le_bytes).concat()),
        ] {
            let buffer = PixelBuffer::new(1, 1, format, bytes).unwrap();
            let out = enhance(&buffer, &Adjustments::default().with(Saturation, 50.0), 1).unwrap();
            let red = match format {
                PixelFormat::Rgba16F => half::f16::from_le_bytes([out.data()[0], out.data()[1]]).to_f32(),
                _ => f32::from_le_bytes(out.data()[..4].try_into().unwrap()),
            };
            assert!((red - 4.0).abs() < 0.02, "{format:?} {red}");
        }
    }

    #[test]
    fn auto_stretches_a_flat_picture_and_leaves_one_tone_alone() {
        let flat = rgba8(100, 100, |x, _| [90 + (x / 4) as u8, 90 + (x / 4) as u8, 90 + (x / 4) as u8, 255]);
        let auto = auto_adjustments(&flat);
        assert!(auto.get(Contrast) > 0.0 && auto.get(Brightness) > 0.0, "{auto:?}");
        assert_eq!((auto.get(Saturation), auto.get(Warmth), auto.get(Tint)), (0.0, 0.0, 0.0));
        assert!(auto_adjustments(&rgba8(8, 8, |_, _| [30, 40, 50, 255])).is_identity());
        assert!(auto_adjustments(&rgba8(8, 8, |x, _| [x as u8, 0, 0, 0])).is_identity());
        assert!(auto_adjustments(&rgba8(1, 1, |_, _| [255; 4])).is_identity());
    }

    #[test]
    fn auto_does_not_crush_a_dark_or_a_bright_picture() {
        let mean = |b: &PixelBuffer| b.data().chunks(4).map(|p| f32::from(p[0])).sum::<f32>() / 10_000.0;
        for mirrored in [false, true] {
            let buffer = rgba8(100, 100, |x, y| {
                // mostly dark, a few light tones: 5..=150
                let v = if y < 80 { 5 + x as u8 / 2 } else { 51 + x as u8 };
                let v = if mirrored { 255 - v } else { v };
                [v, v, v, 255]
            });
            let out = enhance(&buffer, &auto_adjustments(&buffer), 100).unwrap();
            let (before, after) = (mean(&buffer), mean(&out));
            assert!((after - 127.5).abs() < (before - 127.5).abs() - 3.0, "{before} -> {after}");
            assert!(out.data().chunks(4).all(|p| p[0] > 0 && p[0] < 255), "mirrored {mirrored}");
        }
    }

    #[test]
    fn auto_cools_a_warm_cast() {
        let warm = rgba8(64, 64, |x, _| [120 + x as u8, 90 + x as u8, 60 + x as u8, 255]);
        assert!(auto_adjustments(&warm).get(Warmth) < 0.0);
    }
}
