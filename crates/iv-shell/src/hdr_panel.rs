//! The "HDR" button of the bottom bar and its popover: how the shown HDR picture is mapped to the
//! screen. The mode is the user's setting for every picture; the exposure is this picture's alone
//! and is never saved. Save, copy and print take what is seen, so both count there too.

use iv_i18n::t;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    Anchor, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, Window, div, px,
};
use iv_core::PixelFormat;
use iv_hdr::{Operator, ToneOptions};

use crate::actions::SLIDER_CONTEXT;
use crate::viewer_shell::ViewerShell;

const MODES: [(Operator, &str); 3] = [
    (Operator::Off, "hdr.off"),
    (Operator::Reinhard, "Reinhard"),
    (Operator::Filmic, "Filmic"),
];

pub(crate) fn exposure_slider() -> SliderState {
    let (min, max) = ToneOptions::EXPOSURE_RANGE;
    SliderState::new().min(min as f32).max(max as f32).step(0.1).default_value(0.0)
}

impl ViewerShell {
    /// Whether the shown picture is mapped to the screen at all; 8-bit ones are not.
    pub fn is_hdr(&self) -> bool {
        self.current.as_ref().is_some_and(|b| b.format() != PixelFormat::Rgba8)
    }

    /// In EV, for the shown picture.
    pub fn exposure(&self) -> f64 {
        self.exposure
    }

    pub fn set_exposure(&mut self, ev: f64, cx: &mut Context<Self>) {
        if ev != self.exposure {
            self.exposure = ev;
            self.apply_tone();
            cx.notify();
        }
    }

    /// For every HDR picture; saved.
    pub fn set_tone_mode(&mut self, mode: Operator, cx: &mut Context<Self>) {
        self.update_config(|c| c.tone_map.operator = mode, cx);
    }

    /// The slider follows the value, which a new file sets back to zero.
    pub(crate) fn sync_exposure_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.exposure != self.slider_exposure {
            self.slider_exposure = self.exposure;
            let value = self.exposure as f32;
            self.exposure_slider.update(cx, |s, cx| s.set_value(value, window, cx));
        }
    }

    /// `None` when there is nothing to map, or the picture is being edited.
    pub(crate) fn hdr_button(&self, cx: &Context<Self>) -> Option<HdrButton> {
        (self.is_hdr() && self.editing.is_none()).then(|| HdrButton {
            shell: cx.entity().downgrade(),
            slider: self.exposure_slider.clone(),
            mode: self.config.tone_map.operator,
            exposure: self.exposure,
        })
    }
}

pub(crate) struct HdrButton {
    shell: WeakEntity<ViewerShell>,
    slider: Entity<SliderState>,
    mode: Operator,
    exposure: f64,
}

impl HdrButton {
    pub fn render(self) -> impl IntoElement {
        let Self { shell, slider, mode, exposure } = self;
        let opened = shell.clone();
        let popover = Popover::new("bottom-hdr-popover")
            // grows upwards, out of the bar
            .anchor(Anchor::BottomRight)
            .trigger(Button::new("bottom-hdr-button").ghost().small().label("HDR").tooltip(t("hdr.tooltip")))
            .on_open_change(move |open: &bool, _: &mut Window, cx: &mut App| {
                if *open {
                    opened.update(cx, |shell, cx| shell.stop_slideshow(cx)).ok();
                }
            })
            .content(move |_, _, cx| {
                let shell = shell.clone();
                let selected = MODES.iter().position(|(m, _)| *m == mode);
                div()
                    .id("bottom-hdr-content")
                    .test_support()
                    // once Tab is in here, the arrows step the control, not the folder
                    .key_context(SLIDER_CONTEXT)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(px(320.))
                    .child(t("hdr.mode"))
                    .child(
                        RadioGroup::horizontal("tone-mode")
                            .children(MODES.iter().map(|(_, name)| t(name)))
                            .selected_index(selected)
                            .on_change(move |i: &usize, _, cx| {
                                shell.update(cx, |s, cx| s.set_tone_mode(MODES[*i].0, cx)).ok();
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .pt_2()
                            .child(t("hdr.exposure"))
                            .child(div().text_color(cx.theme().muted_foreground).child(format!("{exposure:.1}"))),
                    )
                    .child(Slider::new(&slider).accessibility_label(t("hdr.exposure")))
            });
        div().id("bottom-hdr").test_support().child(popover)
    }
}
