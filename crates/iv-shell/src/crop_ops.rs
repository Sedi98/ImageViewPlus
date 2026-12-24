//! The crop tool on the shell: the mouse on the frame, the ratio, applying it and the frame with
//! its handles drawn over the picture. The rules of the frame are in [`Cropping`].

use iv_i18n::tf;
use std::sync::Arc;

use gpui_kit::{Context, Div, IntoElement, ParentElement as _, Styled as _, div, px};

use iv_tools::crop::Shape;
use iv_view::Point;

use crate::cropping::Cropping;
use crate::viewer_shell::ViewerShell;

/// Room around the fitted image, so that the handles are not cut off.
const MARGIN: f64 = 20.0;
/// How far from the frame, in logical units, a press still grabs it.
const GRAB: f64 = 8.0;
/// Thickness and length of a handle, and how far it sticks out of the frame.
const BAR: f32 = 6.0;
const ARM: f32 = 24.0;
const OUT: f32 = 4.0;

impl ViewerShell {
    pub fn cropping(&self) -> &Cropping {
        &self.cropping
    }

    pub(crate) fn canvas_inset(&self) -> f64 {
        if self.cropping.is_active() { MARGIN } else { 0.0 }
    }

    /// Image coordinate of canvas point `at` (also outside the image) and the grab distance for it.
    fn image_point(&self, at: Point) -> Option<(Point, f64)> {
        let surface = self.surface.as_ref()?.borrow();
        let vp = surface.viewport();
        Some((vp.image_point_unbounded(at)?, GRAB * vp.dpi() / vp.factor().max(1e-6)))
    }

    pub(crate) fn begin_crop_drag(&mut self, at: Point, cx: &mut Context<Self>) {
        if self.is_comparing() || self.straightening.preview_size().is_some() {
            return;
        }
        if let Some((p, tol)) = self.image_point(at) {
            self.cropping.begin_drag_tol(p, tol);
            cx.notify();
        }
    }

    pub(crate) fn drag_crop(&mut self, at: Point, cx: &mut Context<Self>) {
        let (Some((p, _)), Some(size)) = (self.image_point(at), self.state.size()) else { return };
        if self.cropping.drag_to(p, size) {
            cx.notify();
        }
    }

    pub(crate) fn set_crop_aspect(&mut self, kind: Shape, cx: &mut Context<Self>) {
        if let Some(size) = self.state.size() {
            self.cropping.set_aspect(kind, size);
            cx.notify();
        }
    }

    /// Replace the shown image by the framed area, if the frame leaves anything out. The file on
    /// disk is not touched.
    pub fn apply_crop(&mut self, cx: &mut Context<Self>) {
        if !self.cropping.has_pending() || self.refuse_while_previewing(cx) {
            return;
        }
        let Some(buffer) = self.current.clone() else { return };
        match self.cropping.apply(&buffer) {
            Ok(out) => self.commit_edit(Arc::new(out), cx),
            Err(e) => {
                self.state.set_notice(tf("status.cannot_crop", &[("error", &e)]));
                cx.notify();
            }
        }
    }

    /// The frame and its handles, in canvas coordinates.
    pub(crate) fn render_crop_overlay(&self) -> Option<impl IntoElement + use<>> {
        let sel = self.cropping.selection();
        if !self.cropping.is_active() || self.is_comparing() || sel.w <= 0 || sel.h <= 0 {
            return None;
        }
        let surface = self.surface.as_ref()?.borrow();
        let vp = surface.viewport();
        // a straighten preview is another size than the picture the frame is measured on
        let (sx, sy) = self.straightening.preview_size().zip(self.state.size()).map_or((1.0, 1.0), |(shown, full)| {
            (shown.0 as f64 / full.0 as f64, shown.1 as f64 / full.1 as f64)
        });
        let a = vp.canvas_point(Point::new(sel.x as f64 * sx, sel.y as f64 * sy))?;
        let b = vp.canvas_point(Point::new((sel.x + sel.w) as f64 * sx, (sel.y + sel.h) as f64 * sy))?;
        let (l, t, w, h) = (a.x as f32, a.y as f32, (b.x - a.x) as f32, (b.y - a.y) as f32);
        // white with a black edge: visible on any picture and on either theme
        let (light, dark) = (gpui_kit::white(), gpui_kit::black());
        let mut frame = div()
            .absolute()
            .left(px(l))
            .top(px(t))
            .w(px(w))
            .h(px(h))
            .child(div().size_full().border_1().border_color(light).child(div().size_full().border_1().border_color(dark)));
        // all the edges first, so that the two arms of a corner join without a seam
        let bars = handle_bars(w, h);
        for &(x, y, bw, bh) in &bars {
            frame = frame.child(bar(x - 1.0, y - 1.0, bw + 2.0, bh + 2.0).bg(dark));
        }
        for &(x, y, bw, bh) in &bars {
            frame = frame.child(bar(x, y, bw, bh).bg(light));
        }
        Some(frame)
    }
}

fn bar(x: f32, y: f32, w: f32, h: f32) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

/// The L of each corner and the strip in the middle of each edge, as (x, y, width, height)
/// inside a frame of `w` x `h`.
fn handle_bars(w: f32, h: f32) -> Vec<(f32, f32, f32, f32)> {
    let (ax, ay) = (ARM.min(w / 3.0).max(BAR), ARM.min(h / 3.0).max(BAR));
    let (left, top) = (-OUT, -OUT);
    let (right, bottom) = (w + OUT, h + OUT);
    let mut bars = Vec::with_capacity(12);
    for x in [false, true] {
        for y in [false, true] {
            bars.push((if x { right - ax } else { left }, if y { bottom - BAR } else { top }, ax, BAR));
            bars.push((if x { right - BAR } else { left }, if y { bottom - ay } else { top }, BAR, ay));
        }
    }
    let (mx, my) = ((w - ax) / 2.0, (h - ay) / 2.0);
    bars.extend([(mx, top, ax, BAR), (mx, bottom - BAR, ax, BAR), (left, my, BAR, ay), (right - BAR, my, BAR, ay)]);
    bars
}
