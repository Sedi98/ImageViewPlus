//! The controls of the Enhance tab.

use gpui_kit::assets::IconName;
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _, div,
};

use iv_tools::enhance::Adjustment as A;

use crate::edit_panel::centered_slider;
use crate::viewer_shell::ViewerShell;

type Row = (A, &'static str, &'static str, IconName);

const LIGHT: [Row; 5] = [
    (A::Brightness, "adjust-brightness", "Brightness", IconName::Sun),
    (A::Exposure, "adjust-exposure", "Exposure", IconName::Aperture),
    (A::Contrast, "adjust-contrast", "Contrast", IconName::Contrast),
    (A::Highlights, "adjust-highlights", "Highlights", IconName::SunMedium),
    (A::Shadows, "adjust-shadows", "Shadows", IconName::Moon),
];

const COLOR: [Row; 4] = [
    (A::Saturation, "adjust-saturation", "Saturation", IconName::Pipette),
    (A::Warmth, "adjust-warmth", "Warmth", IconName::Thermometer),
    (A::Tint, "adjust-tint", "Tint", IconName::Droplet),
    (A::Sharpness, "adjust-sharpness", "Sharpness", IconName::Gem),
];

impl ViewerShell {
    pub(crate) fn render_enhance_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let shell = cx.entity().downgrade();
        let [light, color] = self.enhancing.open;
        let sections = Accordion::new("enhance-sections")
            .multiple(true)
            .on_toggle_click(move |open, _, cx| {
                let open = [open.contains(&0), open.contains(&1)];
                shell
                    .update(cx, |this, cx| {
                        this.enhancing.open = open;
                        cx.notify();
                    })
                    .ok();
            })
            .item(|item| {
                item.icon(Icon::new(IconName::SunDim)).title("Light").open(light).child(self.render_rows(&LIGHT, cx))
            })
            .item(|item| {
                item.icon(Icon::new(IconName::Palette)).title("Color").open(color).child(self.render_rows(&COLOR, cx))
            });
        div()
            .id("enhance-panel")
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .child(
                Button::new("auto-enhance")
                    .icon(Icon::new(IconName::WandSparkles))
                    .label("Auto enhance")
                    .w_full()
                    .disabled(self.is_comparing())
                    .on_click(cx.listener(|this, _, _, cx| this.auto_enhance(cx))),
            )
            // the accordion fills its parent: this one is as tall as the sections are
            .child(div().flex_none().child(sections))
    }

    fn render_rows(&self, rows: &[Row], cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let values = self.adjustments();
        let mut column = div().flex().flex_col().gap_3();
        for &(which, id, name, icon) in rows {
            let slider = &self.enhancing.sliders[which as usize];
            column = column.child(
                div()
                    .id(id)
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(icon).text_color(muted))
                            .child(div().flex_1().child(name))
                            .child(format!("{:.0}", values.get(which))),
                    )
                    .child(centered_slider(slider, name, self.is_comparing(), cx)),
            );
        }
        column
    }
}
