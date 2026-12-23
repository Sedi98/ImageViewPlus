//! Lossless turns and mirrors: pixels only change places, so every format is kept as it is.
use iv_core::{PixelBuffer, Result};

use crate::crop::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    /// A quarter turn anticlockwise.
    RotateLeft,
    /// A quarter turn clockwise.
    RotateRight,
    /// Left and right change places.
    FlipHorizontal,
    /// Top and bottom change places.
    FlipVertical,
}

/// Where `r`, a rectangle inside an image of `src`, lands when the image is transformed.
pub fn transform_rect(r: Rect, src: (u32, u32), how: Transform) -> Rect {
    use Transform::*;
    let (w, h) = (src.0 as i32, src.1 as i32);
    match how {
        RotateRight => Rect { x: h - r.y - r.h, y: r.x, w: r.h, h: r.w },
        RotateLeft => Rect { x: r.y, y: w - r.x - r.w, w: r.h, h: r.w },
        FlipHorizontal => Rect { x: w - r.x - r.w, ..r },
        FlipVertical => Rect { y: h - r.y - r.h, ..r },
    }
}

/// Side of a tile in pixels.
const TILE: usize = 32;

pub fn transform(buffer: &PixelBuffer, how: Transform) -> Result<PixelBuffer> {
    use Transform::*;
    let (w, h) = (buffer.width() as usize, buffer.height() as usize);
    let (out_w, out_h) = match how {
        RotateLeft | RotateRight => (h, w),
        FlipHorizontal | FlipVertical => (w, h),
    };
    let bpp = buffer.format().bytes_per_pixel();
    let data = buffer.data();
    let mut out = vec![0; data.len()];
    // square tiles: a quarter turn reads the source column by column, which misses the cache on
    // every pixel of a large picture unless the neighbours are used while they are in it
    for top in (0..out_h).step_by(TILE) {
        for left in (0..out_w).step_by(TILE) {
            for y in top..(top + TILE).min(out_h) {
                for x in left..(left + TILE).min(out_w) {
                    // the source pixel that lands on (x, y)
                    let (sx, sy) = match how {
                        RotateRight => (y, h - 1 - x),
                        RotateLeft => (w - 1 - y, x),
                        FlipHorizontal => (w - 1 - x, y),
                        FlipVertical => (x, h - 1 - y),
                    };
                    let (from, to) = ((sy * w + sx) * bpp, (y * out_w + x) * bpp);
                    out[to..to + bpp].copy_from_slice(&data[from..from + bpp]);
                }
            }
        }
    }
    PixelBuffer::new(out_w as u32, out_h as u32, buffer.format(), out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    /// 3x2, every byte of a pixel is its index: 0 1 2 / 3 4 5.
    fn numbered(format: PixelFormat) -> PixelBuffer {
        let data = (0..6u8).flat_map(|i| vec![i; format.bytes_per_pixel()]).collect();
        PixelBuffer::new(3, 2, format, data).unwrap()
    }

    fn pixels(b: &PixelBuffer) -> Vec<u8> {
        b.data().chunks(b.format().bytes_per_pixel()).map(|p| p[0]).collect()
    }

    #[test]
    fn four_quarter_turns_over_tile_edges_give_the_picture_back() {
        let (w, h) = (TILE as u32 * 2 + 5, TILE as u32 + 3);
        let data = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        let src = PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap();
        let mut out = transform(&src, Transform::RotateRight).unwrap();
        assert_eq!(out.data()[..4], src.data()[((h - 1) * w * 4) as usize..][..4]);
        for _ in 0..3 {
            out = transform(&out, Transform::RotateRight).unwrap();
        }
        assert_eq!(out, src);
    }

    #[test]
    fn turns_and_mirrors_move_whole_pixels() {
        for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F, PixelFormat::Rgba32F] {
            let src = numbered(format);
            for (how, size, order) in [
                (Transform::RotateRight, (2, 3), [3, 0, 4, 1, 5, 2]),
                (Transform::RotateLeft, (2, 3), [2, 5, 1, 4, 0, 3]),
                (Transform::FlipHorizontal, (3, 2), [2, 1, 0, 5, 4, 3]),
                (Transform::FlipVertical, (3, 2), [3, 4, 5, 0, 1, 2]),
            ] {
                let out = transform(&src, how).unwrap();
                assert_eq!((out.width(), out.height()), size, "{how:?}");
                assert_eq!(pixels(&out), order, "{how:?} {format:?}");
                assert!(out.data().chunks(format.bytes_per_pixel()).all(|p| p.iter().all(|b| *b == p[0])));
            }
        }
    }

    #[test]
    fn a_rectangle_lands_on_the_same_pixels_as_the_image() {
        use crate::crop::crop;
        use iv_core::PixelFormat;
        let data: Vec<u8> = (0..7 * 5 * 4).map(|i| i as u8).collect();
        let image = PixelBuffer::new(7, 5, PixelFormat::Rgba8, data).unwrap();
        let r = Rect { x: 1, y: 2, w: 4, h: 2 };
        for how in [Transform::RotateLeft, Transform::RotateRight, Transform::FlipHorizontal, Transform::FlipVertical] {
            let moved = transform_rect(r, (7, 5), how);
            let cut_then_turned = transform(&crop(&image, r).unwrap(), how).unwrap();
            let turned_then_cut = crop(&transform(&image, how).unwrap(), moved).unwrap();
            assert_eq!(cut_then_turned.data(), turned_then_cut.data(), "{how:?}");
            assert_eq!(cut_then_turned.width(), turned_then_cut.width(), "{how:?}");
        }
    }
}
