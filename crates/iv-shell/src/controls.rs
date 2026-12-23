use iv_view::{Fit, Point, Viewport};

/// One mouse-wheel notch, in the units [`Controls::wheel`] takes.
pub const WHEEL_NOTCH: f64 = 1.0;

/// Zoom ratio of one notch at normal speed.
const STEP: f64 = 1.1;

/// Pointer and keyboard commands on a [`Viewport`]; GPU-free so it is testable on its own.
/// Points are in the canvas' own logical coordinates (origin at its top-left corner).
/// Each command returns whether the viewport changed (so the caller knows to redraw).
#[derive(Debug)]
pub struct Controls {
    drag_from: Option<Point>,
    zoom_speed: f64,
}

impl Default for Controls {
    fn default() -> Self {
        Self { drag_from: None, zoom_speed: 1.0 }
    }
}

/// Distance of one keyboard pan step, in logical pixels.
pub const PAN_STEP: f64 = 60.0;

impl Controls {
    pub fn new() -> Self {
        Self::default()
    }

    /// Multiplier of every zoom step (wheel and keyboard); non-finite or non-positive keeps 1.
    pub fn set_zoom_speed(&mut self, speed: f64) {
        self.zoom_speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
    }

    /// Keyboard pan: `dx`/`dy` in steps, `> 0` moves the view right/down.
    pub fn pan_steps(&self, vp: &mut Viewport, dx: f64, dy: f64) -> bool {
        vp.pan_by(dx * PAN_STEP, dy * PAN_STEP)
    }

    /// Wheel zoom anchored at the cursor; `notches > 0` zooms in.
    pub fn wheel(&self, vp: &mut Viewport, notches: f64, at: Point) -> bool {
        vp.zoom_by(STEP.powf(notches * self.zoom_speed), Some(at))
    }

    /// Keyboard zoom around the centre of the canvas.
    pub fn zoom_in(&self, vp: &mut Viewport) -> bool {
        vp.zoom_by(STEP.powf(self.zoom_speed), None)
    }

    pub fn zoom_out(&self, vp: &mut Viewport) -> bool {
        vp.zoom_by(STEP.powf(-self.zoom_speed), None)
    }

    /// Scale to fit the window (not manual, so it follows window resizes).
    pub fn fit(&self, vp: &mut Viewport) -> bool {
        vp.fit(Fit::Contain);
        true
    }

    /// 100%: one image pixel per device pixel, around `at` (or the centre).
    pub fn actual_size(&self, vp: &mut Viewport, at: Option<Point>) -> bool {
        vp.zoom_to(1.0, at)
    }

    /// The factor the user picked (slider or list), around the centre of the canvas.
    pub fn zoom_to(&self, vp: &mut Viewport, factor: f64) -> bool {
        vp.zoom_to(factor, None)
    }

    /// Double-click: from 100% back to fit, from anything else to 100% at the cursor.
    pub fn toggle_fit_actual(&self, vp: &mut Viewport, at: Point) -> bool {
        if (vp.factor() - 1.0).abs() < 1e-9 {
            self.fit(vp)
        } else {
            self.actual_size(vp, Some(at))
        }
    }

    pub fn begin_drag(&mut self, at: Point) {
        self.drag_from = Some(at);
    }

    pub fn is_dragging(&self) -> bool {
        self.drag_from.is_some()
    }

    /// The image follows the cursor: dragging right moves the view left.
    pub fn drag_to(&mut self, vp: &mut Viewport, at: Point) -> bool {
        let Some(from) = self.drag_from.replace(at) else {
            return false;
        };
        vp.pan_by(from.x - at.x, from.y - at.y)
    }

    pub fn end_drag(&mut self) {
        self.drag_from = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_view::{Rect, Size};

    /// A 1000x500 image in a 400x400 area, fitted.
    fn viewport() -> Viewport {
        let mut v = Viewport::new();
        v.set_canvas(Size::new(400.0, 400.0), Rect::new(0.0, 0.0, 400.0, 400.0));
        v.set_image_size(Size::new(1000.0, 500.0));
        v.fit(Fit::Contain);
        v
    }

    #[test]
    fn wheel_up_zooms_in_and_down_zooms_out() {
        let c = Controls::new();
        let mut v = viewport();
        let fit = v.factor();
        assert!(c.wheel(&mut v, WHEEL_NOTCH, Point::new(200.0, 200.0)));
        assert!(v.factor() > fit);
        let zoomed = v.factor();
        assert!(c.wheel(&mut v, -WHEEL_NOTCH, Point::new(200.0, 200.0)));
        assert!(v.factor() < zoomed);
    }

    #[test]
    fn keyboard_zoom_uses_the_centre() {
        let c = Controls::new();
        let mut v = viewport();
        let before = v.factor();
        assert!(c.zoom_in(&mut v));
        assert!(v.factor() > before);
        assert!(c.zoom_out(&mut v));
        assert!(
            (v.factor() - before).abs() < 1e-9,
            "a step in and out cancel"
        );
    }

    #[test]
    fn fit_restores_the_fitted_factor() {
        let c = Controls::new();
        let mut v = viewport();
        let fit = v.factor();
        c.zoom_in(&mut v);
        c.fit(&mut v);
        assert!((v.factor() - fit).abs() < 1e-9);
    }

    #[test]
    fn actual_size_is_factor_one() {
        let c = Controls::new();
        let mut v = viewport();
        assert!(c.actual_size(&mut v, None));
        assert_eq!(v.factor(), 1.0);
    }

    #[test]
    fn double_click_toggles_between_actual_and_fit() {
        let c = Controls::new();
        let mut v = viewport();
        let fit = v.factor();
        c.toggle_fit_actual(&mut v, Point::new(100.0, 100.0));
        assert_eq!(v.factor(), 1.0);
        c.toggle_fit_actual(&mut v, Point::new(100.0, 100.0));
        assert!((v.factor() - fit).abs() < 1e-9);
    }

    #[test]
    fn drag_pans_opposite_to_the_cursor() {
        let mut c = Controls::new();
        let mut v = viewport();
        c.actual_size(&mut v, None); // 1000 px wide image in a 400 px area: pannable
        let before = v.source();
        c.begin_drag(Point::new(300.0, 200.0));
        assert!(c.drag_to(&mut v, Point::new(250.0, 200.0))); // cursor left by 50
        assert_eq!(
            v.source().x,
            before.x + 50.0,
            "view moves right: image follows the cursor"
        );
        assert_eq!(v.source().y, before.y);
    }

    #[test]
    fn drag_is_relative_to_the_last_move_and_stops_on_release() {
        let mut c = Controls::new();
        let mut v = viewport();
        c.actual_size(&mut v, None);
        c.begin_drag(Point::new(300.0, 200.0));
        c.drag_to(&mut v, Point::new(290.0, 200.0));
        let x = v.source().x;
        c.drag_to(&mut v, Point::new(280.0, 200.0));
        assert_eq!(v.source().x, x + 10.0);
        c.end_drag();
        assert!(!c.is_dragging());
        assert!(!c.drag_to(&mut v, Point::new(100.0, 100.0)));
    }

    #[test]
    fn zoom_speed_scales_the_step_and_rejects_nonsense() {
        let mut slow = Controls::new();
        let mut fast = Controls::new();
        slow.set_zoom_speed(0.5);
        fast.set_zoom_speed(2.0);
        let (mut a, mut b, mut base) = (viewport(), viewport(), viewport());
        slow.zoom_in(&mut a);
        fast.zoom_in(&mut b);
        Controls::new().zoom_in(&mut base);
        assert!(a.factor() < base.factor() && base.factor() < b.factor());
        slow.set_zoom_speed(f64::NAN);
        slow.set_zoom_speed(-3.0);
        let mut c = viewport();
        slow.zoom_in(&mut c);
        assert_eq!(c.factor(), base.factor(), "bad speed falls back to 1");
    }

    #[test]
    fn pan_steps_move_the_view() {
        let c = Controls::new();
        let mut v = viewport();
        c.actual_size(&mut v, None);
        let x = v.source().x;
        assert!(c.pan_steps(&mut v, 1.0, 0.0));
        assert_eq!(v.source().x, x + PAN_STEP);
        assert!(c.pan_steps(&mut v, -1.0, 0.0));
        assert_eq!(v.source().x, x);
        assert!(!c.pan_steps(&mut v, 0.0, 0.0));
    }

    #[test]
    fn drag_without_press_does_nothing() {
        let mut c = Controls::new();
        let mut v = viewport();
        assert!(!c.drag_to(&mut v, Point::new(1.0, 1.0)));
    }
}
