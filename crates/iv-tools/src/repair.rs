//! Object removal: what a brush stroke covers is filled with texture taken from around it.
//! `mask` says which pixels are covered, `fill` invents them.

mod fill;
mod mask;
mod smooth;

use iv_core::{Error, PixelBuffer, PixelFormat, Result};

/// Context around the covered area that texture may come from, in pixels.
const CONTEXT: (usize, usize) = (48, 384);

/// `buffer` with everything under the stroke replaced. `points` and `radius` are in image pixels;
/// a stroke that closes on itself covers its inside too. `None` when the stroke misses the image.
/// Pixels outside the covered area keep their bytes.
pub fn repair(buffer: &PixelBuffer, points: &[(f32, f32)], radius: f32) -> Result<Option<PixelBuffer>> {
    let size = (buffer.width() as usize, buffer.height() as usize);
    let Some(area) = mask::Mask::of_stroke(size, points, radius, CONTEXT) else { return Ok(None) };

    let pixel = buffer.format().bytes_per_pixel();
    let offset = |x: usize, y: usize| ((area.top + y) * size.0 + area.left + x) * pixel;
    let mut picture = fill::Picture::new(area.width, area.height);
    for y in 0..area.height {
        for x in 0..area.width {
            let i = y * area.width + x;
            let at = offset(x, y);
            let [r, g, b, a] = read(&buffer.data()[at..at + pixel], buffer.format());
            let a = a.clamp(0.0, 1.0);
            let look = |c: f32| match buffer.format() {
                PixelFormat::Rgba8 => c,
                // linear light without a ceiling: bright spots must not outweigh everything else
                _ => (c.clamp(0.0, 1e4) / (1.0 + c.clamp(0.0, 1e4))).sqrt(),
            };
            picture.look[i] = [look(r) * a, look(g) * a, look(b) * a, a];
            picture.value[i] = [r * a, g * a, b * a, a];
            picture.hole[i] = area.covered[i];
        }
    }
    let filled = fill::fill(picture).ok_or_else(|| Error::Other("there is not enough picture around to fill from".into()))?;

    let mut data = buffer.data().to_vec();
    for y in 0..area.height {
        for x in 0..area.width {
            let i = y * area.width + x;
            if !area.covered[i] {
                continue;
            }
            let [r, g, b, a] = filled[i];
            let colour = |c: f32| if a > 0.0 { c / a } else { 0.0 };
            let at = offset(x, y);
            write([colour(r), colour(g), colour(b), a], &mut data[at..at + pixel], buffer.format());
        }
    }
    PixelBuffer::new(buffer.width(), buffer.height(), buffer.format(), data).map(Some)
}

/// One pixel as numbers; what is not finite counts as black.
fn read(p: &[u8], format: PixelFormat) -> [f32; 4] {
    let v: [f32; 4] = match format {
        PixelFormat::Rgba8 => std::array::from_fn(|i| f32::from(p[i]) / 255.0),
        PixelFormat::Rgba16F => std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32()),
        PixelFormat::Rgba32F => std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]])),
    };
    v.map(|c| if c.is_finite() { c } else { 0.0 })
}

fn write(v: [f32; 4], to: &mut [u8], format: PixelFormat) {
    for (i, c) in v.into_iter().enumerate() {
        match format {
            PixelFormat::Rgba8 => to[i] = (c * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
            PixelFormat::Rgba16F => to[2 * i..2 * i + 2].copy_from_slice(&half::f16::from_f32(c).to_le_bytes()),
            PixelFormat::Rgba32F => to[4 * i..4 * i + 4].copy_from_slice(&c.to_le_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, at: impl Fn(u32, u32) -> [u8; 4]) -> PixelBuffer {
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| at(x, y)).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    /// Vertical stripes 6 px wide, with a red square in the middle.
    fn stripes_with_an_object() -> PixelBuffer {
        picture(160, 120, |x, y| {
            if (70..90).contains(&x) && (50..70).contains(&y) {
                [255, 0, 0, 255]
            } else if (x / 6) % 2 == 0 {
                [30, 30, 30, 255]
            } else {
                [220, 220, 220, 255]
            }
        })
    }

    fn pixel(b: &PixelBuffer, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * b.width() + x) * 4) as usize;
        b.data()[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_stripes_go_on_through_the_hole() {
        let source = stripes_with_an_object();
        let out = repair(&source, &[(74.0, 60.0), (86.0, 60.0)], 16.0).unwrap().unwrap();
        let mut wrong = 0;
        for y in 46..74 {
            for x in 66..94 {
                let want = if (x / 6) % 2 == 0 { 30 } else { 220 };
                wrong += u32::from(pixel(&out, x, y)[0].abs_diff(want) > 40);
                assert!(pixel(&out, x, y)[1] > 0, "red is left at {x}, {y}: {:?}", pixel(&out, x, y));
            }
        }
        assert!(wrong < 40, "{wrong} of 784 pixels do not continue the stripes");
    }

    #[test]
    fn a_gradient_has_no_seam() {
        let source = picture(200, 200, |x, _| [(x / 2 + 60) as u8, 100, 100, 255]);
        let out = repair(&source, &[(100.0, 100.0)], 15.0).unwrap().unwrap();
        for x in 80..120 {
            assert!(pixel(&out, x, 100)[0].abs_diff(pixel(&source, x, 100)[0]) <= 8, "at {x}: {:?}", pixel(&out, x, 100));
        }
    }

    #[test]
    fn outside_the_brush_every_byte_stays_in_all_formats() {
        for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F, PixelFormat::Rgba32F] {
            let bytes = format.bytes_per_pixel();
            // any bytes, NaN and infinity among them for the float formats
            let data: Vec<u8> = (0..64 * 64 * bytes).map(|i| (i * 37 % 256) as u8).collect();
            let mut data = data;
            data[..bytes].fill(0xff);
            let source = PixelBuffer::new(64, 64, format, data).unwrap();
            let out = repair(&source, &[(32.0, 32.0)], 6.0).unwrap().unwrap();
            assert_eq!((out.width(), out.height(), out.format()), (64, 64, format));
            for (i, (a, b)) in source.data().chunks(bytes).zip(out.data().chunks(bytes)).enumerate() {
                let (dx, dy) = ((i % 64) as f32 + 0.5 - 32.0, (i / 64) as f32 + 0.5 - 32.0);
                if dx.hypot(dy) > 6.0 {
                    assert_eq!(a, b, "{format:?} pixel {i}");
                }
            }
        }
    }

    #[test]
    fn a_closed_loop_covers_its_inside() {
        let source = picture(160, 160, |x, y| {
            if (70..90).contains(&x) && (70..90).contains(&y) { [255, 0, 0, 255] } else { [40, 90, 40, 255] }
        });
        // a ring far enough from the square that only its inside reaches it
        let ring: Vec<(f32, f32)> = (0..=40)
            .map(|i| {
                let a = i as f32 / 41.0 * std::f32::consts::TAU;
                (80.0 + 30.0 * a.cos(), 80.0 + 30.0 * a.sin())
            })
            .collect();
        let out = repair(&source, &ring, 4.0).unwrap().unwrap();
        assert_eq!(pixel(&out, 80, 80), [40, 90, 40, 255]);
    }

    #[test]
    fn a_very_bright_pixel_on_the_rim_does_not_spread_into_the_fill() {
        let data: Vec<u8> = (0..128 * 128)
            .flat_map(|i| {
                // a sun just outside the brush
                let v: f32 = if (i % 128, i / 128) == (73, 64) { 50_000.0 } else { 0.5 };
                [v, v, v, 1.0]
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        let source = PixelBuffer::new(128, 128, PixelFormat::Rgba32F, data).unwrap();
        let out = repair(&source, &[(64.0, 64.0)], 9.0).unwrap().unwrap();
        let at = |x: usize, y: usize| f32::from_le_bytes(out.data()[(y * 128 + x) * 16..][..4].try_into().unwrap());
        let brightest = (58..71).flat_map(|y| (58..71).map(move |x| (x, y))).map(|(x, y)| at(x, y)).fold(0.0, f32::max);
        assert!(brightest < 2.0, "the fill glows: {brightest}");
    }

    #[test]
    fn a_diagonal_edge_goes_on_through_the_hole() {
        let side = |x: u32, y: u32| if x + y < 160 { 40u8 } else { 200 };
        let source = picture(160, 160, |x, y| [side(x, y), side(x, y), side(x, y), 255]);
        let out = repair(&source, &[(74.0, 86.0), (86.0, 74.0)], 12.0).unwrap().unwrap();
        let wrong = (68..92)
            .flat_map(|y| (68..92).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&out, x, y)[0].abs_diff(side(x, y)) > 40)
            .count();
        assert!(wrong < 30, "{wrong} of 576 pixels are on the wrong side of the edge");
    }

    #[test]
    fn a_hole_at_the_border_and_in_a_corner_is_filled() {
        let source = picture(120, 90, |x, y| {
            if x < 14 && y < 14 { [255, 0, 0, 255] } else { [40, 90, 40, 255] }
        });
        let out = repair(&source, &[(0.0, 0.0), (8.0, 8.0)], 12.0).unwrap().unwrap();
        for y in 0..14 {
            for x in 0..14 {
                assert_eq!(pixel(&out, x, y), [40, 90, 40, 255], "at {x}, {y}");
            }
        }
    }

    #[test]
    fn a_huge_hole_is_filled_completely() {
        let source = picture(600, 600, |x, y| {
            if (150..450).contains(&x) && (150..450).contains(&y) { [255, 0, 0, 255] } else { [40, 90, 40, 255] }
        });
        let out = repair(&source, &[(300.0, 300.0)], 230.0).unwrap().unwrap();
        assert!(out.data().chunks(4).all(|p| p == [40, 90, 40, 255]));
    }

    #[test]
    fn the_same_stroke_gives_the_same_picture() {
        let source = stripes_with_an_object();
        let stroke = [(72.0, 55.0), (88.0, 65.0)];
        assert_eq!(repair(&source, &stroke, 14.0).unwrap(), repair(&source, &stroke, 14.0).unwrap());
    }

    #[test]
    fn strokes_that_cannot_be_filled() {
        let source = stripes_with_an_object();
        assert_eq!(repair(&source, &[(-50.0, -50.0)], 10.0).unwrap(), None);
        assert_eq!(repair(&source, &[], 10.0).unwrap(), None);
        assert!(repair(&source, &[(80.0, 60.0)], 500.0).is_err());
        let tiny = picture(4, 4, |_, _| [1, 2, 3, 255]);
        assert!(repair(&tiny, &[(2.0, 2.0)], 1.0).is_err());
    }
}
