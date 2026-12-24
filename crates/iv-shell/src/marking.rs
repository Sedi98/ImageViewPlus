//! Markup on the shell's side: pen or eraser, the chosen ink and size, and each stroke as one step
//! of the edit. The drawing itself is in [`iv_tools::markup`].

use iv_i18n::tf;
use std::sync::{Arc, Weak};

use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext as _, Context, Entity, Hsla, rgb};

use iv_core::PixelBuffer;
use iv_tools::markup::{INKS, draw, erase};

use crate::viewer_shell::ViewerShell;

/// Diameter of the pen on screen, in logical units: least, most, start.
const SIZE: (f32, f32, f32) = (2.0, 64.0, 8.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkTool {
    Pen,
    Eraser,
}

pub(crate) struct Marking {
    pub(crate) size: Entity<SliderState>,
    pub(crate) tool: MarkTool,
    /// Index into [`INKS`].
    pub(crate) ink: usize,
    /// Each picture with ink on it, and the picture the eraser brings back under it. Weak: the
    /// history decides how long a step lives.
    layers: Vec<(Weak<PixelBuffer>, Arc<PixelBuffer>)>,
}

impl Marking {
    pub(crate) fn new(cx: &mut Context<ViewerShell>) -> Self {
        let (min, max, start) = SIZE;
        let size = cx.new(|_| SliderState::new().min(min).max(max).step(1.0).default_value(start));
        cx.subscribe(&size, |_, _, _: &SliderEvent, cx| cx.notify()).detach();
        // red is what marks up
        Self { size, tool: MarkTool::Pen, ink: 3, layers: Vec::new() }
    }

    /// The colour the pen draws in; `None` for the eraser.
    pub(crate) fn ink(&self) -> Option<Hsla> {
        (self.tool == MarkTool::Pen).then(|| swatch(self.ink))
    }

    /// What `picture` was before its ink; itself when it carries none.
    fn under(&self, picture: &Arc<PixelBuffer>) -> Arc<PixelBuffer> {
        let found = self.layers.iter().find(|(inked, _)| inked.as_ptr() == Arc::as_ptr(picture));
        found.map_or_else(|| picture.clone(), |(_, under)| under.clone())
    }

    /// Edit mode closed, or its picture is gone.
    pub(crate) fn forget(&mut self) {
        self.layers.clear();
    }
}

/// An ink as a colour of the screen.
pub(crate) fn swatch(ink: usize) -> Hsla {
    let [r, g, b] = INKS[ink].1;
    rgb(u32::from_be_bytes([0, r, g, b])).into()
}

impl ViewerShell {
    pub(crate) fn set_mark_tool(&mut self, tool: MarkTool, cx: &mut Context<Self>) {
        self.marking.tool = tool;
        cx.notify();
    }

    /// Choosing a colour takes up the pen.
    pub(crate) fn set_ink(&mut self, ink: usize, cx: &mut Context<Self>) {
        self.marking.ink = ink;
        self.set_mark_tool(MarkTool::Pen, cx);
    }

    /// Put the finished stroke into the picture. At once, not in the background: the next stroke of
    /// handwriting is already on its way.
    pub(crate) fn ink_stroke(&mut self, cx: &mut Context<Self>) {
        let (Some(stroke), Some(before)) = (self.brush.stroke.take(), self.current.clone()) else { return };
        let (points, radius) = (stroke.line(), stroke.radius as f32);
        let under = self.marking.under(&before);
        let result = match self.marking.tool {
            MarkTool::Pen => draw(&before, &points, radius, INKS[self.marking.ink].1),
            MarkTool::Eraser => erase(&before, &under, &points, radius),
        };
        match result {
            Ok(Some(out)) => {
                let out = Arc::new(out);
                self.marking.layers.retain(|(inked, _)| inked.strong_count() > 0);
                self.marking.layers.push((Arc::downgrade(&out), under));
                self.commit_edit(out, cx);
            }
            Ok(None) => {}
            Err(e) => self.state.set_notice(tf("status.cannot_draw", &[("error", &e)])),
        }
        cx.notify();
    }
}
