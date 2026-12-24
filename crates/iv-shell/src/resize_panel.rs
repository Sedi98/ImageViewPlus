//! The resize sheet: two size inputs, unit, keep ratio, resample filter. The arithmetic is in
//! `ResizeModel`; this view only shows it. "Resize" hands the result size to the shell.

use iv_i18n::{t, tf};
use gpui_kit::component::{
    ActiveTheme, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    form::{Field, Form},
    input::{Input, InputEvent, InputState},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div,
};
use iv_tools::resize::Resample;

use crate::ViewerShell;
use crate::resizing::{ResizeModel, Unit, field_text};

/// Id, key of the name shown.
const FILTERS: &[(Resample, &str, &str)] = &[
    (Resample::Nearest, "Nearest", "resize.nearest"),
    (Resample::Bilinear, "Bilinear", "resize.bilinear"),
    (Resample::CatmullRom, "Bicubic", "resize.bicubic"),
    (Resample::Gaussian, "Gaussian", "resize.gaussian"),
    (Resample::Lanczos3, "Lanczos", "Lanczos"),
];

pub struct ResizePanel {
    shell: WeakEntity<ViewerShell>,
    model: ResizeModel,
    width: Entity<InputState>,
    height: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ResizePanel {
    pub fn new(shell: WeakEntity<ViewerShell>, src: (u32, u32), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = ResizeModel::new(src);
        let width = cx.new(|cx| InputState::new(window, cx).default_value(field_text(model.width())));
        let height = cx.new(|cx| InputState::new(window, cx).default_value(field_text(model.height())));
        let subscriptions = vec![
            cx.subscribe_in(&width, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let v = state.read(cx).value().parse::<f64>().unwrap_or(f64::NAN);
                    if this.model.set_width(v) {
                        this.show_height(window, cx);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&height, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let v = state.read(cx).value().parse::<f64>().unwrap_or(f64::NAN);
                    if this.model.set_height(v) {
                        this.show_width(window, cx);
                    }
                    cx.notify();
                }
            }),
        ];
        Self { shell, model, width, height, _subscriptions: subscriptions }
    }

    pub fn model(&self) -> &ResizeModel {
        &self.model
    }

    fn show_width(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = field_text(self.model.width());
        self.width.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    fn show_height(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = field_text(self.model.height());
        self.height.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    fn set_unit(&mut self, unit: Unit, window: &mut Window, cx: &mut Context<Self>) {
        self.model.set_unit(unit);
        self.show_width(window, cx);
        self.show_height(window, cx);
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = self.model.pixels();
        let filter = self.model.filter;
        if let Some(shell) = self.shell.upgrade() {
            shell.update(cx, |s, cx| s.apply_resize(w, h, filter, cx));
        }
        window.close_sheet(cx);
    }
}

impl Render for ResizePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unit_button = |id: &'static str, label: &'static str, unit: Unit, cx: &mut Context<Self>| {
            let b = Button::new(id).small().label(label).on_click(cx.listener(move |this, _, window, cx| this.set_unit(unit, window, cx)));
            if self.model.unit == unit { b.primary() } else { b }
        };
        let mut filters = div().flex().flex_wrap().gap_1();
        for (f, name, key) in FILTERS.iter().copied() {
            let b = Button::new(SharedString::from(format!("resample-{name}")))
                .small()
                .label(t(key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.filter = f;
                    cx.notify();
                }));
            filters = filters.child(if self.model.filter == f { b.primary() } else { b });
        }
        let (ow, oh) = self.model.pixels();
        let unit = if self.model.unit == Unit::Pixels { "px" } else { "%" };
        div().child(
            Form::new()
                .child(
                    Field::new().label(t("resize.unit")).child(
                        div().flex().gap_1().child(unit_button("unit-px", t("resize.pixels"), Unit::Pixels, cx)).child(unit_button("unit-pct", t("resize.percent"), Unit::Percent, cx)),
                    ),
                )
                .child(Field::new().label(tf("resize.width", &[("unit", &unit)])).child(Input::new(&self.width)))
                .child(Field::new().label(tf("resize.height", &[("unit", &unit)])).child(Input::new(&self.height)))
                .child(
                    Field::new().label_indent(false).child(
                        Switch::new("keep-ratio").label(t("resize.keep_ratio")).checked(self.model.keep_ratio).on_change(cx.listener(|this, on: &bool, _, cx| {
                            this.model.keep_ratio = *on;
                            cx.notify();
                        })),
                    ),
                )
                .child(Field::new().label(t("resize.resample")).child(filters))
                .child(
                    Field::new().label_indent(false).child(
                        div().text_color(cx.theme().muted_foreground).child(tf("resize.result", &[("width", &ow), ("height", &oh)])),
                    ),
                )
                .child(
                    Field::new().label_indent(false).child(
                        Button::new("resize-apply").primary().label(t("resize.apply")).on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    ),
                ),
        )
    }
}
