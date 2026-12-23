//! Drawing over a picture: a pen stroke in one ink, and an eraser that takes ink off again by
//! bringing back the pixels from before it. Both return a new picture, or `None` when not one byte
//! would differ.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use iv_core::{Error, PixelBuffer, PixelFormat, Result};

use crate::enhance::decode;

/// The inks of the pen, as they look on screen (sRGB).
pub const INKS: [(&str, [u8; 3]); 10] = [
    ("Black", [0, 0, 0]),
    ("White", [255, 255, 255]),
    ("Gray", [128, 128, 128]),
    ("Red", [232, 17, 35]),
    ("Orange", [255, 140, 0]),
    ("Yellow", [255, 230, 0]),
    ("Green", [22, 163, 74]),
    ("Blue", [0, 120, 215]),
    ("Purple", [136, 23, 152]),
    ("Pink", [236, 0, 140]),
];

/// `picture` with a round-ended line through `points` (image coordinates) in `ink`.
pub fn draw(picture: &PixelBuffer, points: &[(f32, f32)], radius: f32, ink: [u8; 3]) -> Result<Option<PixelBuffer>> {
    let ink = ink.map(|c| f32::from(c) / 255.0);
    let linear = ink.map(decode);
    let format = picture.format();
    let ink = if format == PixelFormat::Rgba8 { ink } else { linear };
    // fully covered is the ink itself, whatever was there, even what is not a number
    let mut solid = vec![0; format.bytes_per_pixel()];
    write(format, [ink[0], ink[1], ink[2], 1.0], &mut solid);
    stroke(picture, points, radius, |_, coverage, pixel| {
        if coverage >= 1.0 {
            pixel.copy_from_slice(&solid);
        } else {
            write(format, over(ink, coverage, read(format, pixel)), pixel);
        }
    })
}

/// `picture` with `base` brought back along the line. `base` must have the same size and format.
pub fn erase(picture: &PixelBuffer, base: &PixelBuffer, points: &[(f32, f32)], radius: f32) -> Result<Option<PixelBuffer>> {
    if (base.width(), base.height(), base.format()) != (picture.width(), picture.height(), picture.format()) {
        return Err(Error::InvalidBuffer("the picture to restore from is of another shape".into()));
    }
    let format = picture.format();
    stroke(picture, points, radius, |at, coverage, pixel| {
        let under = &base.data()[at..at + pixel.len()];
        if coverage >= 1.0 {
            pixel.copy_from_slice(under);
        } else if pixel != under {
            let (a, b) = (read(format, pixel), read(format, under));
            write(format, between(a, b, coverage), pixel);
        }
    })
}

/// Part of the way from one straight-alpha pixel to another. Colours count as much as they are
/// opaque: a clear pixel has none to give.
fn between(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let alpha = a[3] + (b[3] - a[3]) * t;
    if alpha <= 0.0 {
        return b;
    }
    let mix = |i: usize| (a[i] * a[3] * (1.0 - t) + b[i] * b[3] * t) / alpha;
    [mix(0), mix(1), mix(2), alpha]
}

/// Source over a straight-alpha pixel.
fn over(ink: [f32; 3], coverage: f32, [r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let out = coverage + a * (1.0 - coverage);
    let mix = |new: f32, old: f32| (new * coverage + old * a * (1.0 - coverage)) / out;
    [mix(ink[0], r), mix(ink[1], g), mix(ink[2], b), out]
}

fn read(format: PixelFormat, bytes: &[u8]) -> [f32; 4] {
    std::array::from_fn(|i| match format {
        PixelFormat::Rgba8 => f32::from(bytes[i]) / 255.0,
        PixelFormat::Rgba16F => half::f16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]).to_f32(),
        PixelFormat::Rgba32F => f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]),
    })
}

fn write(format: PixelFormat, values: [f32; 4], bytes: &mut [u8]) {
    for (i, v) in values.into_iter().enumerate() {
        match format {
            PixelFormat::Rgba8 => bytes[i] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            PixelFormat::Rgba16F => bytes[2 * i..2 * i + 2].copy_from_slice(&half::f16::from_f32(v).to_le_bytes()),
            PixelFormat::Rgba32F => bytes[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes()),
        }
    }
}

/// Copy `picture` and give `paint` every pixel the line touches: its byte offset, how much of it is
/// covered (`0..=1`, soft at the edge) and its bytes. Each pixel once, however often the line
/// crosses it. Bands of rows are done side by side: a thick pen covers millions of pixels, and the
/// UI waits.
fn stroke(
    picture: &PixelBuffer,
    points: &[(f32, f32)],
    radius: f32,
    paint: impl Fn(usize, f32, &mut [u8]) + Sync,
) -> Result<Option<PixelBuffer>> {
    let size = (picture.width() as usize, picture.height() as usize);
    let reach = radius.max(0.5) + 0.5;
    let points: Vec<(f32, f32)> = points.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
    let Some(&first) = points.first() else { return Ok(None) };
    let (low, high) = points.iter().fold((first, first), |(low, high), p| {
        ((low.0.min(p.0), low.1.min(p.1)), (high.0.max(p.0), high.1.max(p.1)))
    });
    let (xs, ys) = (span(low.0, high.0, reach, size.0), span(low.1, high.1, reach, size.1));
    if xs.is_empty() || ys.is_empty() {
        return Ok(None);
    }
    let segments: Vec<_> = std::iter::once((first, first)).chain(points.windows(2).map(|p| (p[0], p[1]))).collect();

    let per_pixel = picture.format().bytes_per_pixel();
    let row = size.0 * per_pixel;
    let mut data = picture.data().to_vec();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let band = ys.len().div_ceil(threads).max(16);
    let changed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for (i, rows) in data[ys.start * row..ys.end * row].chunks_mut(band * row).enumerate() {
            let (top, segments, xs) = (ys.start + i * band, &segments, xs.clone());
            let (paint, changed) = (&paint, &changed);
            scope.spawn(move || {
                let mut coverage = vec![0.0f32; xs.len()];
                for (y, line) in (top..).zip(rows.chunks_mut(row)) {
                    coverage.fill(0.0);
                    for &(a, b) in segments {
                        cover_row(&mut coverage, &xs, y, a, b, reach);
                    }
                    for (x, &cover) in xs.clone().zip(&coverage) {
                        if cover <= 0.0 {
                            continue;
                        }
                        let at = y * row + x * per_pixel;
                        let pixel = &mut line[x * per_pixel..(x + 1) * per_pixel];
                        paint(at, cover, pixel);
                        if *pixel != picture.data()[at..at + per_pixel] {
                            changed.store(true, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    });
    if !changed.into_inner() {
        return Ok(None);
    }
    PixelBuffer::new(picture.width(), picture.height(), picture.format(), data).map(Some)
}

/// The pixels from `a` to `b` along one axis that a line `reach` wide on either side can touch.
fn span(a: f32, b: f32, reach: f32, most: usize) -> Range<usize> {
    let low = (a.min(b) - reach).floor().max(0.0) as usize;
    let high = ((a.max(b) + reach).ceil().max(0.0) as usize).min(most);
    low.min(most)..high
}

/// Add what the segment from `a` to `b` covers of row `y` to `coverage`, which starts at `xs.start`.
fn cover_row(coverage: &mut [f32], xs: &Range<usize>, y: usize, a: (f32, f32), b: (f32, f32), reach: f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let py = y as f32 + 0.5 - a.1;
    // the part of the segment near enough to this row: a long slanted one is not near all of it
    let (from, to) = if dy == 0.0 {
        if py.abs() >= reach {
            return;
        }
        (0.0, 1.0)
    } else {
        let (s, t) = ((py - reach) / dy, (py + reach) / dy);
        (s.min(t).max(0.0), s.max(t).min(1.0))
    };
    if from > to {
        return;
    }
    let near = span(a.0 + dx * from, a.0 + dx * to, reach, xs.end);
    let length = dx * dx + dy * dy;
    let (full, none) = ((reach - 1.0).max(0.0).powi(2), reach * reach);
    for x in near.start.max(xs.start)..near.end {
        let kept = &mut coverage[x - xs.start];
        if *kept >= 1.0 {
            continue;
        }
        let px = x as f32 + 0.5 - a.0;
        let t = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
        let (ox, oy) = (px - t * dx, py - t * dy);
        let distance = ox * ox + oy * oy;
        if distance <= full {
            *kept = 1.0;
        } else if distance < none {
            *kept = kept.max((reach - distance.sqrt()).min(1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [255, 0, 0];

    fn flat(w: u32, h: u32, pixel: [u8; 4]) -> PixelBuffer {
        PixelBuffer::new(w, h, PixelFormat::Rgba8, pixel.repeat((w * h) as usize)).unwrap()
    }

    fn at(picture: &PixelBuffer, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * picture.width() + x) * 4) as usize;
        picture.data()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn a_line_colours_what_it_covers_and_nothing_else() {
        let grey = flat(40, 20, [90, 90, 90, 255]);
        let out = draw(&grey, &[(5.0, 10.0), (35.0, 10.0)], 3.0, RED).unwrap().unwrap();
        assert_eq!(at(&out, 20, 10), [255, 0, 0, 255]);
        assert_eq!(at(&out, 20, 2), [90, 90, 90, 255]);
        assert_eq!(at(&out, 0, 0), [90, 90, 90, 255]);
    }

    #[test]
    fn a_circle_stays_hollow() {
        let grey = flat(100, 100, [90, 90, 90, 255]);
        let round: Vec<_> = (0..=36).map(|i| (i as f32 * 10.0).to_radians()).map(|a| (50.0 + 30.0 * a.cos(), 50.0 + 30.0 * a.sin())).collect();
        let out = draw(&grey, &round, 2.0, RED).unwrap().unwrap();
        assert_eq!(at(&out, 80, 50), [255, 0, 0, 255]);
        assert_eq!(at(&out, 50, 50), [90, 90, 90, 255]);
    }

    #[test]
    fn a_crossing_is_not_darker() {
        let grey = flat(40, 40, [90, 90, 90, 255]);
        let once = draw(&grey, &[(0.0, 20.25), (40.0, 20.25)], 3.0, RED).unwrap().unwrap();
        let twice = draw(&grey, &[(0.0, 20.25), (40.0, 20.25), (0.0, 20.25)], 3.0, RED).unwrap().unwrap();
        assert_eq!(once.data(), twice.data());
    }

    #[test]
    fn ink_shows_on_a_transparent_picture() {
        let clear = flat(20, 20, [0, 0, 0, 0]);
        let out = draw(&clear, &[(10.0, 10.0)], 4.0, RED).unwrap().unwrap();
        assert_eq!(at(&out, 10, 10), [255, 0, 0, 255]);
        let edge = out.data().chunks(4).find(|p| p[3] > 0 && p[3] < 255).expect("a soft edge");
        assert_eq!(&edge[..3], &RED, "the edge keeps the ink's colour");
    }

    #[test]
    fn float_pictures_get_the_ink_in_linear_light() {
        for (format, one) in [(PixelFormat::Rgba16F, half::f16::from_f32(0.5).to_le_bytes().to_vec()), (PixelFormat::Rgba32F, 0.5f32.to_le_bytes().to_vec())] {
            let data = one.repeat(10 * 10 * 4);
            let picture = PixelBuffer::new(10, 10, format, data).unwrap();
            let out = draw(&picture, &[(5.0, 5.0)], 3.0, [128, 255, 0]).unwrap().unwrap();
            let i = (5 * 10 + 5) * format.bytes_per_pixel();
            let [r, g, b, a] = read(format, &out.data()[i..]);
            assert!((r - 0.2158).abs() < 0.001 && (g - 1.0).abs() < 0.001 && b == 0.0 && a == 1.0, "{r} {g} {b} {a}");
            let back = erase(&out, &picture, &[(5.0, 5.0)], 6.0).unwrap().unwrap();
            assert_eq!(back.data(), picture.data());
        }
    }

    #[test]
    fn the_eraser_brings_back_exactly_what_was_there() {
        let grey = flat(40, 20, [90, 91, 92, 200]);
        let inked = draw(&grey, &[(5.0, 10.0), (35.0, 10.0)], 3.0, RED).unwrap().unwrap();
        let part = erase(&inked, &grey, &[(20.0, 10.0)], 5.0).unwrap().unwrap();
        assert_eq!(at(&part, 20, 10), [90, 91, 92, 200]);
        assert_eq!(at(&part, 8, 10), [255, 0, 0, 255]);
        let all = erase(&inked, &grey, &[(5.0, 10.0), (35.0, 10.0)], 6.0).unwrap().unwrap();
        assert_eq!(all.data(), grey.data());
    }

    #[test]
    fn erasing_over_transparency_leaves_no_dark_edge() {
        let clear = flat(40, 40, [0, 0, 0, 0]);
        let inked = draw(&clear, &[(5.0, 20.0), (35.0, 20.0)], 6.0, RED).unwrap().unwrap();
        let out = erase(&inked, &clear, &[(20.0, 20.0)], 4.3).unwrap().unwrap();
        assert!(out.data().chunks(4).any(|p| p[3] > 0 && p[3] < 255), "a soft edge");
        for p in out.data().chunks(4).filter(|p| p[3] > 0) {
            assert_eq!(&p[..3], &RED);
        }
    }

    #[test]
    fn ink_covers_what_is_not_a_number() {
        let picture = PixelBuffer::new(10, 10, PixelFormat::Rgba32F, f32::NAN.to_le_bytes().repeat(400)).unwrap();
        let out = draw(&picture, &[(5.0, 5.0)], 3.0, RED).unwrap().unwrap();
        assert_eq!(read(PixelFormat::Rgba32F, &out.data()[55 * 16..]), [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn nothing_to_do_is_no_picture() {
        let grey = flat(20, 20, [90, 90, 90, 255]);
        assert!(draw(&grey, &[(-50.0, -50.0)], 3.0, RED).unwrap().is_none());
        assert!(draw(&grey, &[], 3.0, RED).unwrap().is_none());
        assert!(draw(&grey, &[(10.0, 10.0)], 3.0, [90, 90, 90]).unwrap().is_none());
        assert!(erase(&grey, &grey, &[(10.0, 10.0)], 3.0).unwrap().is_none());
        assert!(erase(&grey, &flat(10, 10, [0; 4]), &[(1.0, 1.0)], 3.0).is_err());
    }
}
