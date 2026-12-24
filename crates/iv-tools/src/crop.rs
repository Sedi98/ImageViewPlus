//! The shapes a crop frame can be locked to, and cutting the frame out.
use iv_core::{Error, PixelBuffer, Result};

/// A rectangle in image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Sizes named after where they are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    InstagramStory,
    InstagramPost,
    FacebookPost,
    XCover,
    YouTube,
    LinkedInCover,
    LinkedInPost,
}

/// What the frame is locked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    Free,
    /// The image's own ratio.
    Original,
    /// Width to height.
    Ratio(u16, u16),
    Preset(Preset),
}

/// The plain ratios offered; each has its turned counterpart here too.
const LISTED: [(u16, u16); 13] =
    [(1, 1), (9, 16), (16, 9), (4, 5), (5, 4), (3, 4), (4, 3), (2, 3), (3, 2), (5, 7), (7, 5), (1, 2), (2, 1)];

impl Shape {
    /// Width to height on an image of `image` pixels; `None` if nothing is locked.
    pub fn ratio(self, image: (u32, u32)) -> Option<(u32, u32)> {
        let (w, h) = match self {
            Shape::Free => return None,
            Shape::Original => image,
            Shape::Ratio(w, h) => (w.into(), h.into()),
            Shape::Preset(p) => match p {
                Preset::InstagramStory => (9, 16),
                Preset::InstagramPost | Preset::FacebookPost => (4, 5),
                Preset::XCover => (3, 1),
                Preset::YouTube => (16, 9),
                Preset::LinkedInCover => (4, 1),
                Preset::LinkedInPost => (400, 209),
            },
        };
        (w > 0 && h > 0).then_some((w, h))
    }

    /// The shape after a quarter turn of the image.
    pub fn turned(self) -> Self {
        match self {
            Shape::Free | Shape::Original => self,
            Shape::Ratio(w, h) if LISTED.contains(&(h, w)) => Shape::Ratio(h, w),
            Shape::Ratio(..) | Shape::Preset(_) => Shape::Free,
        }
    }
}

/// A copy of the part of `rect` that lies inside the image.
pub fn crop(buffer: &PixelBuffer, rect: Rect) -> Result<PixelBuffer> {
    // in i64: the far edge of a rectangle can lie beyond i32
    let span = |from: i32, len: i32, max: u32| {
        let start = i64::from(from).clamp(0, max.into());
        let end = (i64::from(from) + i64::from(len)).clamp(0, max.into());
        (start as usize, (end - start).max(0) as usize)
    };
    let (x, w) = span(rect.x, rect.w, buffer.width());
    let (y, h) = span(rect.y, rect.h, buffer.height());
    if w == 0 || h == 0 {
        return Err(Error::Other(iv_i18n::t("tool.empty_selection").into()));
    }
    let bpp = buffer.format().bytes_per_pixel();
    let stride = buffer.width() as usize * bpp;
    let mut out = Vec::with_capacity(w * h * bpp);
    for row in buffer.data().chunks_exact(stride).skip(y).take(h) {
        out.extend_from_slice(&row[x * bpp..(x + w) * bpp]);
    }
    PixelBuffer::new(w as u32, h as u32, buffer.format(), out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    #[test]
    fn every_shape_has_its_ratio() {
        use Preset::*;
        let img = (400, 300);
        assert_eq!(Shape::Free.ratio(img), None);
        assert_eq!(Shape::Original.ratio(img), Some((400, 300)));
        assert_eq!(Shape::Original.ratio((0, 0)), None);
        assert_eq!(Shape::Ratio(5, 7).ratio(img), Some((5, 7)));
        for (p, r) in [
            (InstagramStory, (9, 16)),
            (InstagramPost, (4, 5)),
            (FacebookPost, (4, 5)),
            (XCover, (3, 1)),
            (YouTube, (16, 9)),
            (LinkedInCover, (4, 1)),
            (LinkedInPost, (400, 209)),
        ] {
            assert_eq!(Shape::Preset(p).ratio(img), Some(r), "{p:?}");
        }
    }

    #[test]
    fn a_quarter_turn_swaps_the_sides() {
        for (w, h) in LISTED {
            assert_eq!(Shape::Ratio(w, h).turned(), Shape::Ratio(h, w));
        }
        for same in [Shape::Free, Shape::Original, Shape::Ratio(1, 1)] {
            assert_eq!(same.turned(), same);
        }
        assert_eq!(Shape::Ratio(3, 1).turned(), Shape::Free);
        assert_eq!(Shape::Preset(Preset::YouTube).turned(), Shape::Free);
    }

    #[test]
    fn crop_copies_the_part_inside_the_image_in_any_format() {
        for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F, PixelFormat::Rgba32F] {
            let bpp = format.bytes_per_pixel();
            let data = (0..6u8).flat_map(|i| vec![i; bpp]).collect();
            let image = PixelBuffer::new(3, 2, format, data).unwrap();
            let out = crop(&image, Rect { x: 1, y: -5, w: 100, h: 100 }).unwrap();
            assert_eq!((out.width(), out.height()), (2, 2));
            let got: Vec<u8> = out.data().chunks(bpp).map(|p| p[0]).collect();
            assert_eq!(got, [1, 2, 4, 5]);
        }
    }

    #[test]
    fn nothing_left_is_an_error() {
        let image = PixelBuffer::new(2, 2, PixelFormat::Rgba8, vec![0; 16]).unwrap();
        for r in [
            Rect::default(),
            Rect { x: 0, y: 0, w: -1, h: 1 },
            Rect { x: 2, y: 0, w: 1, h: 1 },
            Rect { x: i32::MAX, y: 0, w: i32::MAX, h: 1 },
        ] {
            let error = crop(&image, r).unwrap_err().to_string();
            assert!(error.contains("the selection is empty"), "{r:?}: {error}");
        }
    }
}
