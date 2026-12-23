//! Crop tool state of the shell: the selection and the drag that edits it. GPU-free.
//! Coordinates are image pixels (f64 while dragging, whole numbers in the result).
use iv_core::{PixelBuffer, Result};
use iv_tools::crop::{Rect, Shape, crop};
use iv_tools::transform::{Transform, transform_rect};
use iv_view::Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    New { ax: f64, ay: f64 },
    Move { ox: f64, oy: f64 },
    Resize { handle: Handle, l: f64, t: f64, r: f64, b: f64 },
}

#[derive(Debug, Default)]
pub struct Cropping {
    active: bool,
    shape: Shape,
    sel: Rect,
    /// Size of the image the selection is on.
    src: (u32, u32),
    drag: Option<Drag>,
    /// The selection the drag started from, brought back if the drag leaves nothing.
    before_drag: Rect,
}

/// (left, top, width, height) in f64.
type Box4 = (f64, f64, f64, f64);

impl Cropping {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn selection(&self) -> Rect {
        self.sel
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// A frame that would cut something off has been chosen and not applied yet.
    pub fn has_pending(&self) -> bool {
        self.active && self.sel.w > 0 && self.sel.h > 0 && self.sel != whole(self.src)
    }

    /// Opens the tool on the whole of an image of `src`, or closes it.
    pub fn toggle(&mut self, src: Option<(u32, u32)>) {
        if self.active {
            self.close();
        } else if let Some(src) = src {
            self.active = true;
            self.open_on(src);
        }
    }

    pub fn close(&mut self) {
        self.active = false;
        self.drag = None;
    }

    /// A new image replaced the shown one: the selection no longer fits it.
    pub fn reset_for(&mut self, src: (u32, u32)) {
        self.drag = None;
        if self.active {
            self.open_on(src);
        }
    }

    /// The whole image, nothing locked. A ratio is a choice about one
    /// image: carried over, it would leave a crop pending on the next without anybody asking.
    fn open_on(&mut self, src: (u32, u32)) {
        self.src = src;
        self.shape = Shape::Free;
        self.sel = whole(src);
    }

    /// The image was turned or mirrored: the frame and its ratio stay on the same part of it.
    /// `before` is what [`Self::frame`] gave before the pixels changed.
    pub fn follow(&mut self, (sel, shape, src): (Rect, Shape, (u32, u32)), how: Transform) {
        if !self.active || sel.w <= 0 || sel.h <= 0 {
            return;
        }
        self.shape = match how {
            Transform::RotateLeft | Transform::RotateRight => shape.turned(),
            Transform::FlipHorizontal | Transform::FlipVertical => shape,
        };
        self.sel = transform_rect(sel, src, how);
    }

    /// The picture was resampled to `to`: the frame and its ratio stay on the same share of it.
    /// `before` is what [`Self::frame`] gave before the pixels changed.
    pub fn rescale(&mut self, (sel, shape, src): (Rect, Shape, (u32, u32)), to: (u32, u32)) {
        if !self.active || sel.w <= 0 || sel.h <= 0 || src.0 == 0 || src.1 == 0 {
            return;
        }
        let (sx, sy) = (to.0 as f64 / src.0 as f64, to.1 as f64 / src.1 as f64);
        self.shape = shape;
        // the edges are rounded, not the size: a frame on the far edge stays inside
        let edge = |v: i32, k: f64, max: u32| (v as f64 * k).round().clamp(0.0, max as f64) as i32;
        let (x, y) = (edge(sel.x, sx, to.0), edge(sel.y, sy, to.1));
        let (right, bottom) = (edge(sel.x + sel.w, sx, to.0), edge(sel.y + sel.h, sy, to.1));
        self.sel = Rect { x, y, w: (right - x).max(1), h: (bottom - y).max(1) };
    }

    /// The frame as it is now, for [`Self::follow`].
    pub fn frame(&self) -> (Rect, Shape, (u32, u32)) {
        (self.sel, self.shape, self.src)
    }

    /// Lock `kind` and take the largest frame of that shape, in the middle. `Free` keeps the frame.
    pub fn set_aspect(&mut self, kind: Shape, src: (u32, u32)) {
        self.shape = kind;
        self.src = src;
        if let Some((rw, rh)) = self.shape.ratio(src) {
            let (sw, sh) = (src.0 as f64, src.1 as f64);
            let rho = rw as f64 / rh as f64;
            let (w, h) = if sw / rho > sh { (sh * rho, sh) } else { (sw, sw / rho) };
            self.sel = to_rect(((sw - w) / 2.0, (sh - h) / 2.0, w, h));
        }
    }

    /// Mouse down at `p`. `tol` is the grab distance in image pixels (a few screen pixels).
    pub fn begin_drag(&mut self, p: Point) -> bool { self.begin_drag_tol(p, 0.0) }

    pub fn begin_drag_tol(&mut self, p: Point, tol: f64) -> bool {
        if !self.active {
            return false;
        }
        let s = self.sel;
        self.before_drag = s;
        let (l, t, r, b) = (s.x as f64, s.y as f64, (s.x + s.w) as f64, (s.y + s.h) as f64);
        self.drag = Some(if let Some(handle) = (s.w > 0 && s.h > 0).then(|| hit(p, (l, t, r, b), tol)).flatten() {
            Drag::Resize { handle, l, t, r, b }
        } else if s.w > 0 && s.h > 0 && p.x >= l && p.x <= r && p.y >= t && p.y <= b {
            Drag::Move { ox: p.x - l, oy: p.y - t }
        } else {
            Drag::New { ax: p.x, ay: p.y }
        });
        true
    }

    /// The pointer moved to `p` while dragging. Returns whether the selection changed.
    pub fn drag_to(&mut self, p: Point, src: (u32, u32)) -> bool {
        let Some(drag) = self.drag else { return false };
        let ratio = self.shape.ratio(src).map(|(a, b)| a as f64 / b as f64);
        let (sw, sh) = (src.0 as f64, src.1 as f64);
        let px = p.x.clamp(0.0, sw);
        let py = p.y.clamp(0.0, sh);
        let b: Box4 = match drag {
            Drag::Move { ox, oy } => (px - ox, py - oy, self.sel.w as f64, self.sel.h as f64),
            Drag::New { ax, ay } => {
                let (ax, ay) = (ax.clamp(0.0, sw), ay.clamp(0.0, sh));
                let (dx, dy) = (px - ax, py - ay);
                let (mut w, mut h) = (dx.abs(), dy.abs());
                if let Some(rho) = ratio {
                    if w / rho > h { h = w / rho } else { w = h * rho }
                }
                (if dx >= 0.0 { ax } else { ax - w }, if dy >= 0.0 { ay } else { ay - h }, w, h)
            }
            Drag::Resize { handle, l, t, r, b } => resize(handle, (l, t, r, b), (px, py), ratio),
        };
        let new = to_rect(fit(b, src));
        let changed = new != self.sel;
        self.sel = new;
        changed
    }

    pub fn end_drag(&mut self) {
        if self.drag.take().is_some() && (self.sel.w == 0 || self.sel.h == 0) {
            self.sel = self.before_drag;
        }
    }

    /// The cropped copy of `buffer`.
    pub fn apply(&self, buffer: &PixelBuffer) -> Result<PixelBuffer> {
        crop(buffer, self.sel)
    }
}

/// Which handle of the box (l,t,r,b) `p` grabs: within `tol` of an edge. A corner also takes the
/// press along its two arms, which are about three times as long as `tol`.
fn hit(p: Point, (l, t, r, b): (f64, f64, f64, f64), tol: f64) -> Option<Handle> {
    let in_x = p.x >= l - tol && p.x <= r + tol;
    let in_y = p.y >= t - tol && p.y <= b + tol;
    if !(in_x && in_y) {
        return None;
    }
    let near = |v: f64, edge: f64| (v - edge).abs() <= tol;
    let (w, n, e, s) = (near(p.x, l), near(p.y, t), near(p.x, r), near(p.y, b));
    // a small box keeps a middle third for each edge
    let (ax, ay) = ((3.0 * tol).min((r - l) / 3.0).max(tol), (3.0 * tol).min((b - t) / 3.0).max(tol));
    let (by_w, by_e) = (p.x <= l + ax, p.x >= r - ax);
    let (by_n, by_s) = (p.y <= t + ay, p.y >= b - ay);
    if (w && by_n) || (n && by_w) {
        Some(Handle::NW)
    } else if (e && by_n) || (n && by_e) {
        Some(Handle::NE)
    } else if (w && by_s) || (s && by_w) {
        Some(Handle::SW)
    } else if (e && by_s) || (s && by_e) {
        Some(Handle::SE)
    } else if w {
        Some(Handle::W)
    } else if e {
        Some(Handle::E)
    } else if n {
        Some(Handle::N)
    } else {
        s.then_some(Handle::S)
    }
}

fn resize(h: Handle, (l, t, r, b): (f64, f64, f64, f64), (px, py): (f64, f64), ratio: Option<f64>) -> Box4 {
    use Handle::*;
    let (mut nl, mut nt, mut nr, mut nb) = (l, t, r, b);
    if matches!(h, W | NW | SW) { nl = px }
    if matches!(h, E | NE | SE) { nr = px }
    if matches!(h, N | NW | NE) { nt = py }
    if matches!(h, S | SW | SE) { nb = py }
    // crossing the opposite edge flips the box
    let (nl, nr) = (nl.min(nr), nl.max(nr));
    let (nt, nb) = (nt.min(nb), nt.max(nb));
    let (mut w, mut hh) = (nr - nl, nb - nt);
    let Some(rho) = ratio else { return (nl, nt, w, hh) };
    let (mut x, mut y) = (nl, nt);
    match h {
        E | W => {
            hh = w / rho;
            y = (t + b) / 2.0 - hh / 2.0;
        }
        N | S => {
            w = hh * rho;
            x = (l + r) / 2.0 - w / 2.0;
        }
        _ => {
            let (nw, nh) = if w / rho > hh { (w, w / rho) } else { (hh * rho, hh) };
            // keep the corner opposite to the dragged one fixed
            if matches!(h, NW | SW) { x = nr - nw } else { x = nl }
            if matches!(h, NW | NE) { y = nb - nh } else { y = nt }
            (w, hh) = (nw, nh);
        }
    }
    (x, y, w, hh)
}

/// Shrinks the box into the image (keeping its shape) and moves it inside.
fn fit((x, y, w, h): Box4, src: (u32, u32)) -> Box4 {
    let (sw, sh) = (src.0 as f64, src.1 as f64);
    let k = (sw / w.max(1e-9)).min(sh / h.max(1e-9)).min(1.0);
    let (w, h) = (w * k, h * k);
    (x.clamp(0.0, sw - w), y.clamp(0.0, sh - h), w, h)
}

fn whole(src: (u32, u32)) -> Rect {
    Rect { x: 0, y: 0, w: src.0.min(i32::MAX as u32) as i32, h: src.1.min(i32::MAX as u32) as i32 }
}

fn to_rect((x, y, w, h): Box4) -> Rect {
    Rect { x: x.round() as i32, y: y.round() as i32, w: w.round() as i32, h: h.round() as i32 }
}


#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    const SRC: (u32, u32) = (400, 300);
    fn pt(x: f64, y: f64) -> Point { Point::new(x, y) }

    /// Open, with the frame taken away so that a drag draws a new one.
    fn open() -> Cropping {
        let mut c = Cropping::default();
        c.toggle(Some(SRC));
        c.sel = Rect::default();
        c
    }

    #[test]
    fn opens_on_the_whole_image_with_nothing_pending() {
        let mut c = Cropping::default();
        c.toggle(Some(SRC));
        assert_eq!(c.selection(), Rect { x: 0, y: 0, w: 400, h: 300 });
        assert!(!c.has_pending());
        c.begin_drag_tol(pt(400.0, 300.0), 3.0);
        c.drag_to(pt(200.0, 100.0), SRC);
        c.end_drag();
        assert!(c.has_pending());
        c.toggle(Some(SRC));
        assert!(!c.is_active() && !c.has_pending());
        assert!(!c.begin_drag(pt(0.0, 0.0)), "inactive tool ignores the mouse");
    }

    #[test]
    fn a_drag_that_leaves_nothing_keeps_the_frame() {
        let mut c = Cropping::default();
        c.toggle(Some(SRC));
        c.sel = Rect { x: 100, y: 100, w: 50, h: 50 };
        c.begin_drag(pt(-20.0, 10.0));
        c.drag_to(pt(-30.0, 200.0), SRC);
        c.end_drag();
        assert_eq!(c.selection(), Rect { x: 100, y: 100, w: 50, h: 50 });
    }

    #[test]
    fn a_corner_takes_the_press_along_its_arms() {
        let b = (0.0, 0.0, 300.0, 300.0);
        assert_eq!(hit(pt(-5.0, -5.0), b, 8.0), Some(Handle::NW), "outer part of the handle");
        assert_eq!(hit(pt(20.0, 2.0), b, 8.0), Some(Handle::NW));
        assert_eq!(hit(pt(2.0, 280.0), b, 8.0), Some(Handle::SW));
        assert_eq!(hit(pt(150.0, -5.0), b, 8.0), Some(Handle::N));
        assert_eq!(hit(pt(150.0, 150.0), b, 8.0), None);
    }

    #[test]
    fn new_selection_works_in_every_direction_and_stays_in_the_image() {
        let mut c = open();
        c.begin_drag(pt(200.0, 150.0));
        c.drag_to(pt(150.0, 100.0), SRC);
        assert_eq!(c.selection(), Rect { x: 150, y: 100, w: 50, h: 50 });
        c.drag_to(pt(-500.0, 900.0), SRC);
        assert_eq!(c.selection(), Rect { x: 0, y: 150, w: 200, h: 150 }, "pointer beyond the image is clamped");
    }

    #[test]
    fn dragging_inside_moves_and_never_leaves_the_image() {
        let mut c = open();
        c.begin_drag(pt(100.0, 100.0));
        c.drag_to(pt(200.0, 200.0), SRC);
        c.end_drag();
        c.begin_drag_tol(pt(150.0, 150.0), 2.0);
        c.drag_to(pt(1000.0, 1000.0), SRC);
        assert_eq!(c.selection(), Rect { x: 300, y: 200, w: 100, h: 100 });
        c.drag_to(pt(-1000.0, -1000.0), SRC);
        assert_eq!((c.selection().x, c.selection().y), (0, 0));
    }

    #[test]
    fn handles_resize_and_flip_over_the_opposite_edge() {
        let mut c = open();
        c.begin_drag(pt(100.0, 100.0));
        c.drag_to(pt(200.0, 200.0), SRC);
        c.end_drag();
        assert!(c.begin_drag_tol(pt(200.5, 150.0), 3.0)); // east edge
        c.drag_to(pt(260.0, 150.0), SRC);
        assert_eq!(c.selection(), Rect { x: 100, y: 100, w: 160, h: 100 });
        c.drag_to(pt(50.0, 150.0), SRC); // past the west edge: flips
        assert_eq!(c.selection(), Rect { x: 50, y: 100, w: 50, h: 100 });
        c.end_drag();
        c.begin_drag_tol(pt(50.0, 100.0), 3.0); // NW corner
        c.drag_to(pt(20.0, 60.0), SRC);
        assert_eq!(c.selection(), Rect { x: 20, y: 60, w: 80, h: 140 });
    }

    #[test]
    fn locked_ratio_new_selection_and_corner_resize() {
        let mut c = open();
        c.set_aspect(Shape::Ratio(1, 1), SRC);
        c.sel = Rect::default();
        c.begin_drag(pt(10.0, 10.0));
        c.drag_to(pt(110.0, 40.0), SRC);
        let s = c.selection();
        assert_eq!((s.w, s.h), (100, 100), "the long side decides");
        c.end_drag();
        c.begin_drag_tol(pt(110.0, 110.0), 3.0); // SE
        c.drag_to(pt(160.0, 140.0), SRC);
        let s = c.selection();
        assert_eq!((s.x, s.y, s.w, s.h), (10, 10, 150, 150));
    }

    #[test]
    fn locked_ratio_edge_resize_keeps_the_other_axis_centred() {
        let mut c = open();
        c.set_aspect(Shape::Ratio(2, 1), SRC);
        c.sel = Rect::default();
        c.begin_drag(pt(100.0, 100.0));
        c.drag_to(pt(200.0, 150.0), SRC);
        c.end_drag();
        assert_eq!(c.selection(), Rect { x: 100, y: 100, w: 100, h: 50 });
        c.begin_drag_tol(pt(200.0, 125.0), 3.0); // E
        c.drag_to(pt(300.0, 125.0), SRC);
        assert_eq!(c.selection(), Rect { x: 100, y: 75, w: 200, h: 100 });
    }

    #[test]
    fn a_big_locked_ratio_shrinks_to_fit_the_image() {
        let mut c = open();
        c.set_aspect(Shape::Ratio(16, 9), SRC);
        c.sel = Rect::default();
        c.begin_drag(pt(0.0, 0.0));
        c.drag_to(pt(400.0, 300.0), SRC);
        let s = c.selection();
        assert!(s.x >= 0 && s.y >= 0 && s.x + s.w <= 400 && s.y + s.h <= 300, "{s:?}");
        assert!((s.w as f64 / s.h as f64 - 16.0 / 9.0).abs() < 0.05, "{s:?}");
    }

    #[test]
    fn choosing_a_ratio_takes_the_largest_centred_frame() {
        let mut c = open();
        c.sel = Rect { x: 10, y: 10, w: 20, h: 20 };
        c.set_aspect(Shape::Ratio(1, 1), SRC);
        assert_eq!(c.selection(), Rect { x: 50, y: 0, w: 300, h: 300 });
        c.set_aspect(Shape::Preset(iv_tools::crop::Preset::LinkedInCover), SRC);
        assert_eq!(c.selection(), Rect { x: 0, y: 100, w: 400, h: 100 });
        c.set_aspect(Shape::Free, SRC);
        assert_eq!(c.selection().h, 100, "free leaves it as is");
    }

    #[test]
    fn a_ratio_does_not_carry_over_to_the_next_image() {
        let mut c = open();
        c.set_aspect(Shape::Ratio(16, 9), SRC);
        c.reset_for((100, 100));
        assert_eq!(c.shape(), Shape::Free);
        assert!(!c.has_pending());
    }

    #[test]
    fn a_turned_image_takes_the_frame_and_the_ratio_with_it() {
        let mut c = open();
        c.set_aspect(Shape::Ratio(2, 1), SRC);
        let before = c.frame();
        c.reset_for((300, 400));
        c.follow(before, Transform::RotateRight);
        assert_eq!(c.shape(), Shape::Ratio(1, 2));
        assert_eq!(c.selection(), Rect { x: 50, y: 0, w: 200, h: 400 });
    }

    #[test]
    fn a_rescaled_frame_on_the_far_edge_stays_inside() {
        let mut c = Cropping::default();
        c.toggle(Some((2000, 2000)));
        c.rescale((Rect { x: 1000, y: 1000, w: 1000, h: 1000 }, Shape::Free, (2000, 2000)), (1501, 1501));
        let s = c.selection();
        assert_eq!((s.x + s.w, s.y + s.h), (1501, 1501), "{s:?}");
    }

    #[test]
    fn apply_crops_the_selection_and_empty_fails() {
        let buf = PixelBuffer::new(4, 4, PixelFormat::Rgba8, vec![9; 64]).unwrap();
        let mut c = Cropping::default();
        c.toggle(Some((4, 4)));
        c.sel = Rect::default();
        assert!(c.apply(&buf).is_err(), "empty selection");
        c.begin_drag(pt(1.0, 1.0));
        c.drag_to(pt(3.0, 4.0), (4, 4));
        let out = c.apply(&buf).unwrap();
        assert_eq!((out.width(), out.height()), (2, 3));
    }

    #[test]
    fn a_new_image_resets_the_selection() {
        let mut c = open();
        c.begin_drag(pt(1.0, 1.0));
        c.drag_to(pt(300.0, 200.0), SRC);
        c.end_drag();
        c.reset_for((50, 50));
        assert_eq!(c.selection(), Rect { x: 0, y: 0, w: 50, h: 50 });
        assert!(!c.is_dragging());
    }
}
