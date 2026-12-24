//! The controls of the Repair tab, and the hint over the picture.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, div, px,
};

use crate::actions::SLIDER_CONTEXT;
use crate::edit_panel::EditTab;
use crate::viewer_shell::ViewerShell;

const HINT: &str = "repair.hint";

impl ViewerShell {
    pub(crate) fn render_repair_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let shell = cx.entity().downgrade();
        let sections = Accordion::new("repair-sections")
            .on_toggle_click(move |open, _, cx| {
                let open = open.contains(&0);
                shell
                    .update(cx, |this, cx| {
                        this.repairing.open = open;
                        cx.notify();
                    })
                    .ok();
            })
            .item(|item| {
                let name = div().min_w_0().truncate().child(t("repair.remove_objects"));
                let title = div().flex().flex_1().min_w_0().items_center().justify_between().gap_2().child(name).child(
                    div()
                        .id("repair-info")
                        .flex_none()
                        .child(Icon::new(IconName::Info))
                        .tooltip(|window, cx| Tooltip::new(t(HINT)).build(window, cx)),
                );
                item.icon(Icon::new(IconName::Eraser))
                    .title(title)
                    .open(self.repairing.open)
                    .child(self.render_brush_size(cx))
            });
        div()
            .id("repair-panel")
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            // the accordion fills its parent: this one is as tall as the section is
            .child(div().flex_none().child(sections))
    }

    fn render_brush_size(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let size = self.repairing.brush.read(cx).value().end();
        div()
            .id("brush-size")
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::CircleDot).text_color(muted))
                    .child(div().flex_1().child(t("repair.brush_size")))
                    .child(format!("{size:.0}")),
            )
            .child(
                div().key_context(SLIDER_CONTEXT).child(
                    Slider::new(&self.repairing.brush)
                        .text_color(cx.theme().primary)
                        .accessibility_label(t("repair.brush_size"))
                        .disabled(self.is_comparing()),
                ),
            )
    }

    /// What to do, until the first stroke; what is happening, while one is filled in. At the foot
    /// of the picture, and no press is caught by it.
    pub(crate) fn render_repair_hint(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.edit_tab() != Some(EditTab::Repair) || self.is_comparing() {
            return None;
        }
        let working = self.repairing.is_working();
        if !working && self.repairing.painted {
            return None;
        }
        let theme = cx.theme();
        let (icon, text) = if working {
            (Spinner::new().into_any_element(), t("repair.removing"))
        } else {
            (Icon::new(IconName::Info).into_any_element(), t(HINT))
        };
        Some(
            div().absolute().left_0().right_0().bottom_4().flex().justify_center().px_4().child(
                div()
                    .id("repair-hint")
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .max_w(px(360.))
                    .px_4()
                    .py_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .text_sm()
                    .child(div().flex_none().child(icon))
                    .child(div().min_w_0().child(text)),
            ),
        )
    }
}
