//! The sliders of the Enhance tab and "Auto enhance": see `preview` for how they preview and
//! commit.

use iv_i18n::{t, tf};
use std::sync::{Arc, Weak};

use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext as _, Context, Entity, Window};

use iv_core::{PixelBuffer, PixelFormat};
use iv_tools::enhance::{Adjustment, Adjustments, auto_adjustments, enhance};
use iv_tools::straighten::straighten;

use crate::edit_panel::EditTab;
use crate::preview::Previewed;
use crate::viewer_shell::ViewerShell;

/// Up to this many pixels the preview is the full picture, so zoom and pan stay where they are;
/// a larger one is previewed at the size of the canvas. Float samples cost about three times as
/// much to adjust, on the UI thread.
const FULL_PREVIEW_PIXELS: u64 = 4_000_000;
const FULL_PREVIEW_FLOAT_PIXELS: u64 = 1_500_000;

pub(crate) struct Enhancing {
    pub(crate) tool: Previewed<Adjustments>,
    /// In the order of [`Adjustment::ALL`].
    pub(crate) sliders: Vec<Entity<SliderState>>,
    /// Which of the Light and Color sections are open.
    pub(crate) open: [bool; 2],
    /// The base shrunk to the canvas, made once per base and size.
    proxy: Option<(Weak<PixelBuffer>, Arc<PixelBuffer>)>,
}

impl Enhancing {
    pub(crate) fn new(cx: &mut Context<ViewerShell>) -> Self {
        let sliders = Adjustment::ALL
            .map(|which| {
                let slider = cx.new(|_| SliderState::new().min(-100.0).max(100.0).step(1.0).default_value(0.0));
                cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| match event {
                    SliderEvent::Change(value) => this.preview_adjustment(which, value.end(), cx),
                    SliderEvent::Release(_) => this.apply_enhance(cx),
                })
                .detach();
                slider
            })
            .into();
        Self { tool: Previewed::default(), sliders, open: [false, true], proxy: None }
    }

    /// Edit mode closed, or its picture is gone.
    pub(crate) fn forget(&mut self) {
        self.tool.forget();
        self.proxy = None;
    }
}

fn longer_side(buffer: &PixelBuffer) -> u32 {
    buffer.width().max(buffer.height())
}

impl ViewerShell {
    /// What the sliders say: of the preview, else of the picture on screen.
    pub fn adjustments(&self) -> Adjustments {
        self.enhancing.tool.value_of(self.current.as_ref())
    }

    pub(crate) fn sync_enhance_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let values = self.adjustments();
        for (which, slider) in Adjustment::ALL.into_iter().zip(&self.enhancing.sliders) {
            let value = values.get(which);
            if slider.read(cx).value().end() != value {
                slider.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
    }

    fn may_enhance(&self) -> bool {
        self.editing.is_some() && self.edit_tab == EditTab::Enhance && !self.is_comparing() && self.pending.is_none()
    }

    /// Show one slider moved, without changing anything yet.
    pub fn preview_adjustment(&mut self, which: Adjustment, value: f32, cx: &mut Context<Self>) {
        if self.may_enhance() {
            self.preview_adjustments(self.adjustments().with(which, value), cx);
        }
    }

    fn preview_adjustments(&mut self, values: Adjustments, cx: &mut Context<Self>) {
        let Some(current) = self.current.clone() else { return };
        let base = self.enhancing.tool.base_for(&current);
        let done = self
            .preview_source(&base)
            .and_then(|source| enhance(&source, &values, longer_side(&base)).map_err(|e| e.to_string()))
            .and_then(|shown| self.show_preview(Arc::new(shown)));
        match done {
            Ok(size) => self.enhancing.tool.show(values, size),
            Err(e) => self.state.set_notice(tf("status.cannot_enhance", &[("error", &e)])),
        }
        cx.notify();
    }

    /// The pixels a preview is computed from.
    fn preview_source(&mut self, base: &Arc<PixelBuffer>) -> Result<Arc<PixelBuffer>, String> {
        let most = if base.format() == PixelFormat::Rgba8 { FULL_PREVIEW_PIXELS } else { FULL_PREVIEW_FLOAT_PIXELS };
        if u64::from(base.width()) * u64::from(base.height()) <= most {
            return Ok(base.clone());
        }
        let Some(surface) = &self.surface else { return Ok(base.clone()) };
        let size = surface.borrow().shrink_to_canvas((base.width(), base.height()));
        if let Some((from, small)) = &self.enhancing.proxy
            && from.as_ptr() == Arc::as_ptr(base)
            && (small.width(), small.height()) == size
        {
            return Ok(small.clone());
        }
        let small = Arc::new(straighten(base, 0.0, size).map_err(|e| e.to_string())?);
        self.enhancing.proxy = Some((Arc::downgrade(base), small.clone()));
        Ok(small)
    }

    /// A slider was let go: make the preview's values one step of the edit.
    pub fn apply_enhance(&mut self, cx: &mut Context<Self>) {
        self.apply_preview(
            |this| &mut this.enhancing.tool,
            |base, values| enhance(base, &values, longer_side(base)),
            t("status.cannot_enhance_short"),
            cx,
        );
    }

    /// Set every slider to what suits the base picture; one step of the edit.
    pub fn auto_enhance(&mut self, cx: &mut Context<Self>) {
        if !self.may_enhance() {
            return;
        }
        let Some(current) = self.current.clone() else { return };
        let base = self.enhancing.tool.base_for(&current);
        let values = auto_adjustments(&base);
        if values == self.adjustments() {
            if values.is_identity() {
                self.state.set_notice(t("status.nothing_to_enhance"));
                cx.notify();
            }
            return;
        }
        self.preview_adjustments(values, cx);
        self.apply_enhance(cx);
    }
}
