//! Colour picker state of the shell: whether the tool is on and which pixel is under the cursor.
//! GPU-free, so it is tested without a window.
use iv_core::PixelBuffer;
use iv_tools::color::{ColorCodes, Rgba, codes};
use iv_view::Point;

use crate::displayed::Displayed;

/// The pixel last seen under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    pub x: u32,
    pub y: u32,
    pub color: Rgba,
    pub codes: ColorCodes,
}

#[derive(Debug, Default)]
pub struct ColorPicking {
    active: bool,
    hover: Option<Hover>,
}

impl ColorPicking {
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Turning it off forgets the hover.
    pub fn toggle(&mut self) {
        self.active = !self.active;
        if !self.active {
            self.hover = None;
        }
    }

    pub fn hover(&self) -> Option<&Hover> {
        self.hover.as_ref()
    }

    pub fn clear(&mut self) {
        self.hover = None;
    }

    /// The cursor is at `image_point` (image coordinates, `None` outside the image) of `buffer`.
    /// Returns whether what the panel shows changed. Leaving the image keeps the last colour.
    pub(crate) fn hover_at(&mut self, buffer: &PixelBuffer, shown: &Displayed, image_point: Option<Point>) -> bool {
        if !self.active {
            return false;
        }
        let Some(p) = image_point.filter(|p| p.x >= 0.0 && p.y >= 0.0) else { return false };
        let (x, y) = (p.x.floor() as u32, p.y.floor() as u32);
        if self.hover.as_ref().is_some_and(|h| (h.x, h.y) == (x, y)) {
            return false;
        }
        let Some(color) = shown.pixel(buffer, x, y) else { return false };
        self.hover = Some(Hover { x, y, color, codes: codes(color) });
        true
    }

    /// What is under a resting cursor changed (another animation frame, other tone settings):
    /// read it again.
    pub(crate) fn refresh(&mut self, buffer: &PixelBuffer, shown: &Displayed) {
        let Some(h) = &mut self.hover else { return };
        if let Some(color) = shown.pixel(buffer, h.x, h.y) {
            h.color = color;
            h.codes = codes(color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    fn shown() -> Displayed {
        Displayed::new(Default::default(), &Default::default(), Default::default())
    }

    fn buf() -> PixelBuffer {
        // 2x1: red, then half-transparent blue
        PixelBuffer::new(2, 1, PixelFormat::Rgba8, vec![255, 0, 0, 255, 0, 0, 255, 128]).unwrap()
    }

    #[test]
    fn nothing_happens_while_inactive() {
        let mut p = ColorPicking::default();
        assert!(!p.hover_at(&buf(), &shown(), Some(Point::new(0.5, 0.5))));
        assert!(p.hover().is_none());
    }

    #[test]
    fn hover_reads_the_pixel_under_a_fractional_point_and_reports_changes_only() {
        let mut p = ColorPicking::default();
        p.toggle();
        assert!(p.hover_at(&buf(), &shown(), Some(Point::new(0.9, 0.2))));
        let h = p.hover().unwrap();
        assert_eq!((h.x, h.y), (0, 0));
        assert_eq!(h.codes.hex, "#FF0000FF");
        assert!(!p.hover_at(&buf(), &shown(), Some(Point::new(0.1, 0.8))), "same pixel, nothing to redraw");
        assert!(p.hover_at(&buf(), &shown(), Some(Point::new(1.5, 0.0))));
        assert_eq!(p.hover().unwrap().codes.hex, "#0000FF80");
    }

    #[test]
    fn outside_the_image_keeps_the_last_colour() {
        let mut p = ColorPicking::default();
        p.toggle();
        p.hover_at(&buf(), &shown(), Some(Point::new(0.0, 0.0)));
        assert!(!p.hover_at(&buf(), &shown(), None));
        assert!(!p.hover_at(&buf(), &shown(), Some(Point::new(-0.5, 0.0))), "-0.5 must not floor into pixel 0");
        assert!(!p.hover_at(&buf(), &shown(), Some(Point::new(2.0, 0.0))), "one past the right edge");
        assert_eq!(p.hover().unwrap().x, 0);
    }

    #[test]
    fn toggling_off_forgets() {
        let mut p = ColorPicking::default();
        p.toggle();
        p.hover_at(&buf(), &shown(), Some(Point::new(0.0, 0.0)));
        p.toggle();
        assert!(p.hover().is_none() && !p.is_active());
    }

    #[test]
    fn a_new_frame_updates_the_colour_under_a_resting_cursor() {
        let solid = |v: u8| PixelBuffer::new(1, 1, PixelFormat::Rgba8, vec![v, v, v, 255]).unwrap();
        let mut p = ColorPicking::default();
        p.toggle();
        assert!(p.hover_at(&solid(0), &shown(), Some(Point::new(0.5, 0.5))));
        let before = p.hover().unwrap().codes.hex.clone();
        p.refresh(&solid(200), &shown());
        assert_ne!(p.hover().unwrap().codes.hex, before);
    }
}
