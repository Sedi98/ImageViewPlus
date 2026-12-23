//! A tool with sliders, on the shell's side. While a slider moves, only the screen changes; letting
//! go computes the full picture in the background and makes it one step of the edit. Every value
//! is measured on the same base, so adjusting again does not work on what is already adjusted.

use std::sync::{Arc, Weak};

use gpui_kit::{AppContext as _, AsyncApp, Context, WeakEntity};

use iv_core::{PixelBuffer, Result};

use crate::viewer_shell::ViewerShell;

/// The picture the values are measured on, and the results made from it.
struct Origin<P> {
    base: Arc<PixelBuffer>,
    /// Weak: the history decides how long a result lives.
    made: Vec<(Weak<PixelBuffer>, P)>,
}

impl<P: Copy + Default> Origin<P> {
    /// The value of `buffer`, if it is the base or one of its results.
    fn value_of(&self, buffer: &Arc<PixelBuffer>) -> Option<P> {
        if Arc::ptr_eq(&self.base, buffer) {
            return Some(P::default());
        }
        self.made.iter().find(|(made, _)| made.as_ptr() == Arc::as_ptr(buffer)).map(|(_, value)| *value)
    }
}

/// State of one such tool; `P` is what its sliders say, the default meaning "unchanged".
pub(crate) struct Previewed<P> {
    origin: Option<Origin<P>>,
    /// Value and size of the preview that is on screen in place of the current picture.
    preview: Option<(P, (u32, u32))>,
    /// The full picture of the preview's value is being made.
    working: bool,
    /// Tells a result that is still wanted from one that was overtaken.
    generation: u64,
}

impl<P> Default for Previewed<P> {
    fn default() -> Self {
        Self { origin: None, preview: None, working: false, generation: 0 }
    }
}

impl<P: Copy + Default + PartialEq> Previewed<P> {
    /// What the sliders stand at: of the preview, else of the picture on screen.
    pub(crate) fn value_of(&self, current: Option<&Arc<PixelBuffer>>) -> P {
        if let Some((value, _)) = self.preview {
            return value;
        }
        self.origin.as_ref().zip(current).and_then(|(o, current)| o.value_of(current)).unwrap_or_default()
    }

    pub(crate) fn is_previewing(&self) -> bool {
        self.preview.is_some()
    }

    pub(crate) fn preview_size(&self) -> Option<(u32, u32)> {
        self.preview.map(|(_, size)| size)
    }

    /// The base to compute from while `current` is shown; a picture from elsewhere becomes one.
    pub(crate) fn base_for(&mut self, current: &Arc<PixelBuffer>) -> Arc<PixelBuffer> {
        match &self.origin {
            Some(o) if o.value_of(current).is_some() => o.base.clone(),
            _ => {
                self.origin = Some(Origin { base: current.clone(), made: Vec::new() });
                current.clone()
            }
        }
    }

    /// The base `current` was made from; a picture from elsewhere is its own. Changes nothing.
    pub(crate) fn base_of(&self, current: &Arc<PixelBuffer>) -> Arc<PixelBuffer> {
        match &self.origin {
            Some(o) if o.value_of(current).is_some() => o.base.clone(),
            _ => current.clone(),
        }
    }

    /// `value` is chosen but not yet part of the picture: a preview of it is on screen, or only its
    /// result is awaited.
    pub(crate) fn show(&mut self, value: P, size: (u32, u32)) {
        self.settle();
        self.preview = Some((value, size));
    }

    /// The screen shows something else now: no preview, and no result is awaited.
    pub(crate) fn settle(&mut self) {
        self.preview = None;
        self.working = false;
        self.generation += 1;
    }

    /// Edit mode closed, or its picture is gone.
    pub(crate) fn forget(&mut self) {
        self.settle();
        self.origin = None;
    }

    fn record(&mut self, out: &Arc<PixelBuffer>, value: P) {
        if let Some(origin) = &mut self.origin {
            origin.made.retain(|(made, _)| made.strong_count() > 0);
            origin.made.push((Arc::downgrade(out), value));
        }
    }
}

impl ViewerShell {
    fn is_previewing(&self) -> bool {
        self.straightening.is_previewing() || self.enhancing.tool.is_previewing() || self.stylizing.tool.is_previewing()
            || self.repairing.is_working()
    }

    /// The screen does not show `current` yet, so nothing may act on it. Says so when asked to.
    pub(crate) fn refuse_while_previewing(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.is_previewing();
        if busy {
            self.state.set_notice("Still applying the change, try again in a moment");
            cx.notify();
        }
        busy
    }

    /// Put `shown` on screen in place of the current picture, which stays as it is.
    pub(crate) fn show_preview(&mut self, shown: Arc<PixelBuffer>) -> std::result::Result<(u32, u32), String> {
        let Some(surface) = &self.surface else { return Err("there is nothing to draw on".into()) };
        let size = (shown.width(), shown.height());
        let mut surface = surface.borrow_mut();
        surface.set_preview(shown).map_err(|e| e.to_string())?;
        // the file's own brightness, not one measured again on every move
        if let Some(peak) = self.peak {
            surface.set_measured_peak(peak);
        }
        Ok(size)
    }

    /// Drop a preview and put the current picture back.
    pub(crate) fn cancel_preview(&mut self, cx: &mut Context<Self>) {
        if !self.is_previewing() {
            return;
        }
        self.straightening.settle();
        self.enhancing.tool.settle();
        self.stylizing.tool.settle();
        self.repairing.forget();
        self.brush.forget();
        if let (Some(current), Some(surface)) = (self.current.clone(), &self.surface) {
            let mut surface = surface.borrow_mut();
            if surface.replace_image(current).is_ok()
                && let Some(peak) = self.peak
            {
                surface.set_measured_peak(peak);
            }
        }
        cx.notify();
    }

    /// The slider was let go: make the previewed value one step of the edit.
    pub(crate) fn apply_preview<P>(
        &mut self,
        tool: fn(&mut Self) -> &mut Previewed<P>,
        make: impl FnOnce(&PixelBuffer, P) -> Result<PixelBuffer> + Send + 'static,
        failure: &'static str,
        cx: &mut Context<Self>,
    ) where
        P: Copy + Default + PartialEq + Send + 'static,
    {
        let Some(before) = self.current.clone() else { return };
        let state = tool(self);
        let (Some((value, _)), Some(origin)) = (state.preview, &state.origin) else { return };
        if state.working {
            return;
        }
        let (base, unchanged) = (origin.base.clone(), origin.value_of(&before) == Some(value));
        if unchanged {
            self.cancel_preview(cx);
            return;
        }
        if value == P::default() {
            self.commit_previewed(tool, base, value, cx);
            return;
        }
        state.working = true;
        let generation = state.generation;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx.background_spawn(async move { make(&base, value) }).await;
            this.update(cx, |this, cx| {
                let wanted = tool(this).generation == generation
                    && this.current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &before));
                if !wanted {
                    return;
                }
                match result {
                    Ok(out) => this.commit_previewed(tool, Arc::new(out), value, cx),
                    Err(e) => {
                        this.cancel_preview(cx);
                        this.state.set_notice(format!("{failure}: {e}"));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn commit_previewed<P: Copy + Default + PartialEq>(
        &mut self,
        tool: fn(&mut Self) -> &mut Previewed<P>,
        out: Arc<PixelBuffer>,
        value: P,
        cx: &mut Context<Self>,
    ) {
        // the new picture drops the crop frame; bring a chosen one along
        let frame = self.cropping.has_pending().then(|| self.cropping.frame());
        tool(self).record(&out, value);
        self.commit_edit(out.clone(), cx);
        if let Some(frame) = frame
            && self.current.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, &out))
        {
            self.cropping.rescale(frame, (out.width(), out.height()));
        }
    }
}
