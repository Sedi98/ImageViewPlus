//! Straightening: the picture turned by a small angle and cut to the largest frame of its own
//! shape that has no empty corner.

use iv_core::{PixelBuffer, PixelFormat, Result};

/// Size of the straightened picture at its full resolution.
pub fn straightened_size((w, h): (u32, u32), degrees: f32) -> (u32, u32) {
    let k = shrink(w as f64, h as f64, degrees);
    // the margin keeps an exact result from being floored one short
    let cut = |v: u32| ((v as f64 * k + 1e-6).floor() as u32).max(1);
    (cut(w), cut(h))
}

/// How much of each side is left once the empty corners are cut off.
fn shrink(w: f64, h: f64, degrees: f32) -> f64 {
    let (s, c) = (degrees as f64).to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    (w / (w * c + h * s)).min(h / (w * s + h * c))
}

/// `buffer` turned `degrees` clockwise, cut, and sampled into `out` pixels: the full size of
/// [`straightened_size`], or a smaller one for a preview.
pub fn straighten(buffer: &PixelBuffer, degrees: f32, out: (u32, u32)) -> Result<PixelBuffer> {
    let data = match buffer.format() {
        PixelFormat::Rgba8 => sample::<4>(buffer, degrees, out, |p| p.map(f32::from), |v, to| {
            *to = v.map(|c| (c + 0.5) as u8);
        }),
        PixelFormat::Rgba16F => sample::<8>(
            buffer,
            degrees,
            out,
            |p| std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32()),
            |v, to| {
                for (to, c) in to.as_chunks_mut::<2>().0.iter_mut().zip(v) {
                    *to = half::f16::from_f32(c).to_le_bytes();
                }
            },
        ),
        PixelFormat::Rgba32F => sample::<16>(
            buffer,
            degrees,
            out,
            |p| std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]])),
            |v, to| {
                for (to, c) in to.as_chunks_mut::<4>().0.iter_mut().zip(v) {
                    *to = c.to_le_bytes();
                }
            },
        ),
    };
    PixelBuffer::new(out.0, out.1, buffer.format(), data)
}

/// Bilinear sampling, row bands on as many threads as there are cores. Colour is weighted by
/// alpha, so transparent pixels do not bleed into their neighbours.
fn sample<const N: usize>(
    buffer: &PixelBuffer,
    degrees: f32,
    (out_w, out_h): (u32, u32),
    read: impl Fn(&[u8; N]) -> [f32; 4] + Sync,
    write: impl Fn([f32; 4], &mut [u8; N]) + Sync,
) -> Vec<u8> {
    let (w, h) = (buffer.width() as usize, buffer.height() as usize);
    let (source, _) = buffer.data().as_chunks::<N>();
    let (out_w, out_h) = (out_w.max(1) as usize, out_h.max(1) as usize);
    // size of the cut frame in source pixels, and one output pixel's share of it
    let k = shrink(w as f64, h as f64, degrees);
    let (step_x, step_y) = (w as f64 * k / out_w as f64, h as f64 * k / out_h as f64);
    let (s, c) = (degrees as f64).to_radians().sin_cos();
    let (last_x, last_y) = ((w - 1) as f64, (h - 1) as f64);
    let row = |y: usize, out: &mut [u8]| {
        let v = (y as f64 + 0.5 - out_h as f64 / 2.0) * step_y;
        for (x, to) in out.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let u = (x as f64 + 0.5 - out_w as f64 / 2.0) * step_x;
            let px = (u * c + v * s + w as f64 / 2.0 - 0.5).clamp(0.0, last_x);
            let py = (-u * s + v * c + h as f64 / 2.0 - 0.5).clamp(0.0, last_y);
            let (x0, y0) = (px as usize, py as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = ((px - x0 as f64) as f32, (py - y0 as f64) as f32);
            let taps = [
                (y0 * w + x0, (1.0 - fx) * (1.0 - fy)),
                (y0 * w + x1, fx * (1.0 - fy)),
                (y1 * w + x0, (1.0 - fx) * fy),
                (y1 * w + x1, fx * fy),
            ];
            let mut sum = [0.0f32; 4];
            for (index, weight) in taps {
                let p = read(&source[index]);
                let a = weight * p[3];
                sum[0] += p[0] * a;
                sum[1] += p[1] * a;
                sum[2] += p[2] * a;
                sum[3] += a;
            }
            let [r, g, b, a] = sum;
            let colour = |c: f32| if a > 0.0 { c / a } else { 0.0 };
            write([colour(r), colour(g), colour(b), a], to);
        }
    };
    let mut data = vec![0; out_w * out_h * N];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = out_h.div_ceil(threads);
    std::thread::scope(|scope| {
        for (i, rows) in data.chunks_mut(band * out_w * N).enumerate() {
            let row = &row;
            scope.spawn(move || {
                for (j, out) in rows.chunks_mut(out_w * N).enumerate() {
                    row(i * band + j, out);
                }
            });
        }
    });
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba8(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> PixelBuffer {
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    #[test]
    fn zero_degrees_changes_nothing() {
        let buffer = rgba8(37, 11, |x, y| [x as u8, y as u8, (x * y) as u8, 255]);
        assert_eq!(straightened_size((37, 11), 0.0), (37, 11));
        assert_eq!(straighten(&buffer, 0.0, (37, 11)).unwrap().data(), buffer.data());
    }

    #[test]
    fn the_frame_keeps_the_shape_and_shrinks_with_the_angle() {
        assert_eq!(straightened_size((1000, 1000), 45.0), (707, 707));
        assert_eq!(straightened_size((1000, 1000), -45.0), (707, 707));
        let (w, h) = straightened_size((4000, 2000), 10.0);
        assert!((w as f64 / h as f64 - 2.0).abs() < 0.01 && w < 4000, "{w}x{h}");
        assert_eq!(straightened_size((5000, 2), 45.0), (2, 1), "never empty");
    }

    #[test]
    fn no_empty_corner_shows_at_any_angle() {
        for (w, h) in [(64, 64), (200, 20), (20, 200), (1, 1), (3, 500)] {
            let buffer = rgba8(w, h, |_, _| [9, 8, 7, 255]);
            for degrees in [-45.0, -1.0, 7.0, 45.0] {
                let out = straighten(&buffer, degrees, straightened_size((w, h), degrees)).unwrap();
                assert!(out.data().chunks(4).all(|p| p == [9, 8, 7, 255]), "{w}x{h} at {degrees}");
            }
        }
    }

    #[test]
    fn a_positive_angle_turns_clockwise() {
        // white above the middle, black below: turned clockwise the right end of the edge drops
        let buffer = rgba8(100, 100, |_, y| if y < 50 { [255; 4] } else { [0, 0, 0, 255] });
        let size = straightened_size((100, 100), 20.0);
        let out = straighten(&buffer, 20.0, size).unwrap();
        let red = |x: u32, y: u32| out.data()[((y * size.0 + x) * 4) as usize];
        let middle = size.1 / 2;
        assert_eq!(red(size.0 - 3, middle), 255);
        assert_eq!(red(2, middle), 0);
    }

    #[test]
    fn transparent_pixels_do_not_bleed_colour() {
        let buffer = rgba8(40, 40, |x, _| if x < 20 { [255, 0, 0, 255] } else { [0, 255, 0, 0] });
        let out = straighten(&buffer, 13.0, straightened_size((40, 40), 13.0)).unwrap();
        assert!(out.data().chunks(4).filter(|p| p[3] > 0).all(|p| p[0] == 255 && p[1] == 0));
    }

    #[test]
    fn a_preview_can_be_smaller_than_the_result() {
        let buffer = rgba8(400, 200, |_, _| [1, 2, 3, 255]);
        let out = straighten(&buffer, 5.0, (40, 20)).unwrap();
        assert_eq!((out.width(), out.height()), (40, 20));
    }

    #[test]
    fn float_values_above_one_survive() {
        for (format, bytes) in [
            (PixelFormat::Rgba16F, [4.0f32, 2.0, 8.0, 1.0].map(|v| half::f16::from_f32(v).to_le_bytes()).concat()),
            (PixelFormat::Rgba32F, [4.0f32, 2.0, 8.0, 1.0].map(f32::to_le_bytes).concat()),
        ] {
            let buffer = PixelBuffer::new(8, 8, format, bytes.repeat(64)).unwrap();
            let size = straightened_size((8, 8), 30.0);
            let out = straighten(&buffer, 30.0, size).unwrap();
            assert_eq!(out.format(), format);
            // the four weights do not add up to exactly one: allow for rounding
            assert_eq!(out.data().len(), (size.0 * size.1) as usize * format.bytes_per_pixel());
            for pixel in out.data().chunks(format.bytes_per_pixel()) {
                let values: Vec<f32> = match format {
                    PixelFormat::Rgba16F => pixel.chunks(2).map(|c| half::f16::from_le_bytes([c[0], c[1]]).to_f32()).collect(),
                    _ => pixel.chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
                };
                assert!(values.iter().zip([4.0, 2.0, 8.0, 1.0]).all(|(v, want)| (v - want).abs() < 0.01), "{values:?}");
            }
        }
    }
}
