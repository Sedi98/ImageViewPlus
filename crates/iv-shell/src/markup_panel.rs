//! The controls of Markup: pen or eraser, the inks and the size.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _, div, px,
};

use iv_tools::markup::INKS;

use crate::actions::SLIDER_CONTEXT;
use crate::marking::{MarkTool, swatch};
use crate::viewer_shell::ViewerShell;

impl ViewerShell {
    pub(crate) fn render_markup_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tool = self.marking.tool;
        let choice = |id: &'static str, icon: IconName, label: &'static str, picks: MarkTool| {
            Button::new(id)
                .ghost()
                .flex_1()
                .icon(Icon::new(icon))
                .label(label)
                .selected(tool == picks)
                .on_click(cx.listener(move |this, _, _, cx| this.set_mark_tool(picks, cx)))
        };

        let mut inks = div().id("inks").test_support().flex().flex_wrap().gap_1();
        for (index, (name, _)) in INKS.into_iter().enumerate() {
            let chosen = tool == MarkTool::Pen && index == self.marking.ink;
            inks = inks.child(
                Button::new(INK_IDS[index])
                    .ghost()
                    .size(px(36.))
                    .px_0()
                    .rounded_full()
                    .border_2()
                    .border_color(if chosen { theme.primary } else { gpui_kit::transparent_black() })
                    .tooltip(name)
                    .accessibility_label(name)
                    .child(div().size(px(22.)).rounded_full().border_1().border_color(theme.muted_foreground).bg(swatch(index)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_ink(index, cx))),
            );
        }

        let size = self.marking.size.read(cx).value().end();
        div()
            .id("markup-panel")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(choice("mark-pen", IconName::PenLine, "Pen", MarkTool::Pen))
                    .child(choice("mark-eraser", IconName::Eraser, "Eraser", MarkTool::Eraser)),
            )
            .child("Color")
            .child(inks)
            .child(
                div()
                    .id("mark-size")
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().flex().justify_between().child("Size").child(format!("{size:.0}")))
                    .child(
                        div().key_context(SLIDER_CONTEXT).child(
                            Slider::new(&self.marking.size)
                                .text_color(theme.primary)
                                .accessibility_label("Pen size")
                                .disabled(self.is_comparing()),
                        ),
                    ),
            )
    }
}

const INK_IDS: [&str; INKS.len()] =
    ["ink-0", "ink-1", "ink-2", "ink-3", "ink-4", "ink-5", "ink-6", "ink-7", "ink-8", "ink-9"];
