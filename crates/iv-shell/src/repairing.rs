//! The Repair tab: what was brushed over is filled in from its surroundings in the background, as
//! one step of the edit. The rules of the fill are in [`iv_tools::repair`].

use iv_i18n::tf;
use std::sync::Arc;

use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext as _, AsyncApp, Context, Entity, WeakEntity};

use iv_tools::repair::repair;

use crate::viewer_shell::ViewerShell;

/// Diameter of the brush on screen, in logical units.
const BRUSH: (f32, f32, f32) = (4.0, 120.0, 42.0);

pub(crate) struct Repairing {
    pub(crate) brush: Entity<SliderState>,
    /// Whether the Remove objects section is open.
    pub(crate) open: bool,
    /// A stroke was made since the tab was opened: the hint has done its work.
    pub(crate) painted: bool,
    working: bool,
    /// Tells a result that is still wanted from one that was overtaken.
    generation: u64,
}

impl Repairing {
    pub(crate) fn new(cx: &mut Context<ViewerShell>) -> Self {
        let (min, max, start) = BRUSH;
        let brush = cx.new(|_| SliderState::new().min(min).max(max).step(1.0).default_value(start));
        cx.subscribe(&brush, |_, _, _: &SliderEvent, cx| cx.notify()).detach();
        Self { brush, open: true, painted: false, working: false, generation: 0 }
    }

    pub(crate) fn is_working(&self) -> bool {
        self.working
    }

    /// The picture or the tab changed: no result is awaited.
    pub(crate) fn forget(&mut self) {
        self.working = false;
        self.generation += 1;
    }
}

impl ViewerShell {
    /// Whether a stroke is being filled in (also for tests).
    pub fn is_removing(&self) -> bool {
        self.repairing.is_working()
    }

    /// Fill what was drawn over. The stroke stays on screen until that is done.
    pub(crate) fn remove_stroked(&mut self, cx: &mut Context<Self>) {
        let (Some(stroke), Some(before)) = (&self.brush.stroke, self.current.clone()) else { return };
        let (points, radius) = (stroke.line(), stroke.radius as f32);
        self.repairing.working = true;
        let generation = self.repairing.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let source = before.clone();
            let result = cx.background_spawn(async move { repair(&source, &points, radius) }).await;
            this.update(cx, |this, cx| {
                if this.repairing.generation != generation {
                    return;
                }
                // done either way: the brush must not stay busy over another picture
                this.repairing.forget();
                this.brush.forget();
                if !this.current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &before)) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some(out)) => this.commit_edit(Arc::new(out), cx),
                    Ok(None) => {}
                    Err(e) => this.state.set_notice(tf("status.cannot_remove", &[("error", &e)])),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
