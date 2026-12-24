//! The Straighten slider: see `preview` for how it previews and commits.

use iv_i18n::{t, tf};
use std::sync::Arc;

use gpui_kit::{Context, Window};

use iv_tools::straighten::{straighten, straightened_size};

use crate::preview::Previewed;
use crate::viewer_shell::ViewerShell;

/// Degrees, positive is clockwise.
pub(crate) type Straightening = Previewed<f32>;

impl ViewerShell {
    /// Degrees the slider stands at: of the preview, else of the picture on screen.
    pub fn straighten_angle(&self) -> f32 {
        self.straightening.value_of(self.current.as_ref())
    }

    pub(crate) fn sync_straighten_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let angle = self.straighten_angle();
        if self.straighten_slider.read(cx).value().end() != angle {
            self.straighten_slider.update(cx, |s, cx| s.set_value(angle, window, cx));
        }
    }

    /// Show `degrees` without changing anything yet.
    pub fn preview_straighten(&mut self, degrees: f32, cx: &mut Context<Self>) {
        if self.editing.is_none() || self.is_comparing() || self.pending.is_some() {
            return;
        }
        let (Some(current), Some(surface)) = (self.current.clone(), self.surface.clone()) else { return };
        let base = self.straightening.base_for(&current);
        let full = straightened_size((base.width(), base.height()), degrees);
        let size = surface.borrow().shrink_to_canvas(full);
        // at 0 too: the whole picture, without mip levels, would be slow to draw while dragging
        let done = straighten(&base, degrees, size)
            .map_err(|e| e.to_string())
            .and_then(|shown| self.show_preview(Arc::new(shown)));
        match done {
            Ok(size) => self.straightening.show(degrees, size),
            Err(e) => self.state.set_notice(tf("status.cannot_straighten", &[("error", &e)])),
        }
        cx.notify();
    }

    /// The slider was let go: make the preview's angle one step of the edit.
    pub fn apply_straighten(&mut self, cx: &mut Context<Self>) {
        self.apply_preview(
            |this| &mut this.straightening,
            |base, degrees| straighten(base, degrees, straightened_size((base.width(), base.height()), degrees)),
            t("status.cannot_straighten_short"),
            cx,
        );
    }
}
