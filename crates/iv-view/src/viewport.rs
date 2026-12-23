//! The window works in logical units; everything here is computed in device
//! pixels (`logical * dpi`). Zoom factor 1.0 is one image pixel per device pixel.
//!
//! The stored position is the image point at the centre of the area, never
//! rounded. What is drawn is derived from it and snapped to whole device pixels.

use crate::{Point, Rect, Size};

/// Smallest factor the user can zoom to.
pub const MIN_ZOOM: f64 = 0.01;
/// Largest factor the user can zoom to.
pub const MAX_ZOOM: f64 = 100.0;
/// How far, in logical units, a large picture may be dragged past its edge.
pub const OVERPAN: f64 = 32.0;

/// Tolerance for device pixel comparisons.
const EPSILON: f64 = 1e-6;

/// A way of sizing the picture that follows the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// 100% if the picture fits, otherwise shrunk until it does.
    Natural,
    /// As large as possible while whole, enlarging small pictures.
    Contain,
}

#[derive(Debug, Clone)]
pub struct Viewport {
    canvas: Size,
    area: Rect,
    dpi: f64,
    image: Size,
    factor: f64,
    /// `None` once the user has chosen a factor.
    fit: Option<Fit>,
    center: Point,
}

/// One direction of the area, in device pixels.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: f64,
    length: f64,
}

impl Span {
    /// Whole device pixels inside the logical range.
    fn inside(start: f64, length: f64, dpi: f64) -> Self {
        let first = (start * dpi - EPSILON).ceil();
        let end = ((start + length) * dpi + EPSILON).floor();
        Self {
            start: first,
            length: (end - first).max(0.0),
        }
    }

    fn middle(self) -> f64 {
        self.start + self.length / 2.0
    }
}

/// Where one direction of the picture lands.
#[derive(Debug, Clone, Copy)]
struct Placement {
    /// Device position of image pixel 0, possibly outside the area.
    origin: f64,
    /// Device position and length of the visible part.
    shown_at: f64,
    shown: f64,
    /// The visible part in image pixels.
    from: f64,
    pixels: f64,
}

/// The nearest allowed image position for the centre of the area.
fn limit(center: f64, image: f64, factor: f64, span: Span, dpi: f64) -> f64 {
    let scaled = image * factor;
    if scaled <= span.length + EPSILON {
        return image / 2.0;
    }
    // Never more than half the area, or a tiny area could lose the picture.
    let over = (OVERPAN * dpi).min(span.length / 2.0).floor();
    // Offset of the area start from the picture start; whole numbers at both
    // ends, so that rounding cannot leave the range.
    let offset = center * factor - span.length / 2.0;
    let last = (scaled - span.length + over).floor();
    let allowed = offset.clamp(-over, last.max(-over));
    if allowed == offset {
        center
    } else {
        (allowed + span.length / 2.0) / factor
    }
}

fn place(center: f64, image: f64, factor: f64, span: Span, dpi: f64) -> Placement {
    let scaled = image * factor;
    if scaled <= span.length + EPSILON {
        let shown = scaled.min(span.length);
        let origin = span.start + ((span.length - shown) / 2.0 + EPSILON).floor();
        return Placement {
            origin,
            shown_at: origin,
            shown,
            from: 0.0,
            pixels: image,
        };
    }
    let offset =
        (limit(center, image, factor, span, dpi) * factor - span.length / 2.0 + 0.5).floor();
    let first = offset.max(0.0);
    let end = (offset + span.length).min(scaled);
    let from = (first / factor).min(image);
    Placement {
        origin: span.start - offset,
        shown_at: span.start + first - offset,
        shown: end - first,
        from,
        pixels: ((end - first) / factor).min(image - from),
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            canvas: Size::default(),
            area: Rect::default(),
            dpi: 1.0,
            image: Size::default(),
            factor: 1.0,
            fit: Some(Fit::Natural),
            center: Point::default(),
        }
    }
}

impl Viewport {
    pub fn new() -> Self {
        Self::default()
    }

    /// The widget and the rectangle inside it that the picture may occupy.
    pub fn set_canvas(&mut self, canvas: Size, area: Rect) {
        self.canvas = canvas;
        let finite = [area.x, area.y, area.width, area.height]
            .iter()
            .all(|value| value.is_finite());
        self.area = if finite { area } else { Rect::default() };
        self.refit();
    }

    pub fn set_dpi(&mut self, dpi: f64) {
        self.dpi = if dpi.is_finite() && dpi > 0.0 {
            dpi
        } else {
            1.0
        };
        self.refit();
    }

    /// For a new picture, follow with [`Viewport::fit`].
    pub fn set_image_size(&mut self, size: Size) {
        let size = if size.is_empty() {
            Size::default()
        } else {
            size
        };
        if size != self.image {
            self.image = size;
            self.center_picture();
            self.refit();
        }
    }

    pub fn image_size(&self) -> Size {
        self.image
    }

    pub fn dpi(&self) -> f64 {
        self.dpi
    }

    pub fn factor(&self) -> f64 {
        self.factor
    }

    /// The visible part of the image, in image pixels.
    pub fn source(&self) -> Rect {
        self.placements().map_or_else(Rect::default, |(x, y)| {
            Rect::new(x.from, y.from, x.pixels, y.pixels)
        })
    }

    /// Where [`Viewport::source`] goes, in logical canvas units.
    pub fn target(&self) -> Rect {
        self.placements().map_or_else(Rect::default, |(x, y)| {
            Rect::new(
                x.shown_at / self.dpi,
                y.shown_at / self.dpi,
                x.shown / self.dpi,
                y.shown / self.dpi,
            )
        })
    }

    pub fn fit(&mut self, fit: Fit) {
        self.fit = Some(fit);
        self.center_picture();
        self.refit();
    }

    /// Zooms so that the image pixel under `anchor` stays there.
    /// Returns whether the factor changed.
    pub fn zoom_to(&mut self, factor: f64, anchor: Option<Point>) -> bool {
        let finite = anchor.is_none_or(|point| point.x.is_finite() && point.y.is_finite());
        let Some((across, down)) = self.spans() else {
            return false;
        };
        if !factor.is_finite() || !finite {
            return false;
        }
        // A fit may lie outside the limits; zooming must not jump back over them.
        let mut factor = factor.clamp(MIN_ZOOM.min(self.factor), MAX_ZOOM.max(self.factor));
        if (factor - 1.0).abs() < 1e-9 {
            factor = 1.0;
        }
        self.fit = None;
        if factor == self.factor {
            return false;
        }

        let canvas = Rect::new(0.0, 0.0, self.canvas.width, self.canvas.height);
        let (x, y) = match anchor.filter(|point| canvas.contains(*point)) {
            Some(point) => (point.x * self.dpi, point.y * self.dpi),
            None => (across.middle(), down.middle()),
        };
        let center = self.limited(self.center, across, down);
        let pixel = Point::new(
            center.x + (x - across.middle()) / self.factor,
            center.y + (y - down.middle()) / self.factor,
        );
        self.factor = factor;
        let moved = Point::new(
            pixel.x - (x - across.middle()) / factor,
            pixel.y - (y - down.middle()) / factor,
        );
        self.center = self.limited(moved, across, down);
        true
    }

    pub fn zoom_by(&mut self, ratio: f64, anchor: Option<Point>) -> bool {
        if !(ratio.is_finite() && ratio > 0.0) {
            return false;
        }
        self.zoom_to((self.factor * ratio).min(f64::MAX), anchor)
    }

    /// Moves the view over the picture; positive is right and down.
    pub fn pan_by(&mut self, dx: f64, dy: f64) -> bool {
        let Some((across, down)) = self.spans() else {
            return false;
        };
        if !(dx.is_finite() && dy.is_finite()) {
            return false;
        }
        let from = self.limited(self.center, across, down);
        let wanted = Point::new(
            from.x + dx * self.dpi / self.factor,
            from.y + dy * self.dpi / self.factor,
        );
        let to = self.limited(wanted, across, down);
        if to == from {
            return false;
        }
        self.center = to;
        true
    }

    /// The image position under a canvas point that is on the picture.
    pub fn image_point(&self, canvas: Point) -> Option<Point> {
        if !self.target().contains(canvas) {
            return None;
        }
        self.image_point_unbounded(canvas)
    }

    /// Like [`Viewport::image_point`], also beyond the picture's edges.
    pub fn image_point_unbounded(&self, canvas: Point) -> Option<Point> {
        let (x, y) = self.placements()?;
        Some(Point::new(
            (canvas.x * self.dpi - x.origin) / self.factor,
            (canvas.y * self.dpi - y.origin) / self.factor,
        ))
    }

    /// The canvas position of an image point.
    pub fn canvas_point(&self, image: Point) -> Option<Point> {
        let (x, y) = self.placements()?;
        Some(Point::new(
            (x.origin + image.x * self.factor) / self.dpi,
            (y.origin + image.y * self.factor) / self.dpi,
        ))
    }

    /// The area in device pixels, if there is a picture and room for it.
    fn spans(&self) -> Option<(Span, Span)> {
        let across = Span::inside(self.area.x, self.area.width, self.dpi);
        let down = Span::inside(self.area.y, self.area.height, self.dpi);
        let usable = !self.image.is_empty() && across.length > 0.0 && down.length > 0.0;
        usable.then_some((across, down))
    }

    fn placements(&self) -> Option<(Placement, Placement)> {
        let (across, down) = self.spans()?;
        Some((
            place(
                self.center.x,
                self.image.width,
                self.factor,
                across,
                self.dpi,
            ),
            place(
                self.center.y,
                self.image.height,
                self.factor,
                down,
                self.dpi,
            ),
        ))
    }

    fn limited(&self, center: Point, across: Span, down: Span) -> Point {
        Point::new(
            limit(center.x, self.image.width, self.factor, across, self.dpi),
            limit(center.y, self.image.height, self.factor, down, self.dpi),
        )
    }

    fn center_picture(&mut self) {
        self.center = Point::new(self.image.width / 2.0, self.image.height / 2.0);
    }

    fn refit(&mut self) {
        let (Some(fit), Some((across, down))) = (self.fit, self.spans()) else {
            return;
        };
        let mut factor = (across.length / self.image.width).min(down.length / self.image.height);
        if fit == Fit::Natural {
            factor = factor.min(1.0);
        }
        if (factor - 1.0).abs() < 1e-9 {
            factor = 1.0;
        }
        self.factor = factor;
    }
}
