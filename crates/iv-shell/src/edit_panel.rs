//! The side panel of edit mode: the tabs and the controls of the open one.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _};
use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, px,
};

use iv_tools::crop::{Preset, Shape};
use iv_tools::transform::Transform;

use crate::frame::content_width;
use crate::actions::SLIDER_CONTEXT;
use crate::viewer_shell::ViewerShell;

/// Width of the panel; a small window gives it at most this share.
const WIDTH: f32 = 320.;
const SHARE: f32 = 0.5;
/// Below this window width the tabs are icons only.
const ICONS_ONLY: f32 = 700.;
/// Box a ratio's shape is drawn in.
const SHAPE: f32 = 18.;

/// Id, key of the name shown, shape.
const RATIOS: [(&str, &str, Shape); 22] = [
    ("Freeform", "ratio.free", Shape::Free),
    ("Original", "common.original", Shape::Original),
    ("Square", "ratio.square", Shape::Ratio(1, 1)),
    ("9:16", "9:16", Shape::Ratio(9, 16)),
    ("16:9", "16:9", Shape::Ratio(16, 9)),
    ("4:5", "4:5", Shape::Ratio(4, 5)),
    ("5:4", "5:4", Shape::Ratio(5, 4)),
    ("3:4", "3:4", Shape::Ratio(3, 4)),
    ("4:3", "4:3", Shape::Ratio(4, 3)),
    ("2:3", "2:3", Shape::Ratio(2, 3)),
    ("3:2", "3:2", Shape::Ratio(3, 2)),
    ("5:7", "5:7", Shape::Ratio(5, 7)),
    ("7:5", "7:5", Shape::Ratio(7, 5)),
    ("1:2", "1:2", Shape::Ratio(1, 2)),
    ("2:1", "2:1", Shape::Ratio(2, 1)),
    ("Instagram story", "ratio.instagram_story", Shape::Preset(Preset::InstagramStory)),
    ("Instagram post", "ratio.instagram_post", Shape::Preset(Preset::InstagramPost)),
    ("Facebook post", "ratio.facebook_post", Shape::Preset(Preset::FacebookPost)),
    ("X cover", "ratio.x_cover", Shape::Preset(Preset::XCover)),
    ("YouTube", "YouTube", Shape::Preset(Preset::YouTube)),
    ("LinkedIn cover", "ratio.linkedin_cover", Shape::Preset(Preset::LinkedInCover)),
    ("LinkedIn post", "ratio.linkedin_post", Shape::Preset(Preset::LinkedInPost)),
];

/// The tabs of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTab {
    Crop,
    Enhance,
    Repair,
    Stylize,
    /// Opened from the edit bar: it has no tab in the panel.
    Markup,
}

/// Width the panel takes of the window, its padding included.
pub(crate) fn panel_width(window: &Window) -> Pixels {
    (content_width(window) * SHARE).min(px(WIDTH))
}

/// A slider with a middle zero over a plain track: nothing is "filled" left of the middle. A
/// focused one takes the arrow keys.
pub(crate) fn centered_slider(
    state: &Entity<SliderState>,
    label: &'static str,
    disabled: bool,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .key_context(SLIDER_CONTEXT)
        .relative()
        .child(div().absolute().left_0().right_0().top_1_2().h(px(3.)).rounded_full().bg(theme.muted_foreground.opacity(0.4)))
        .child(
            Slider::new(state)
                .bg(gpui_kit::transparent_black())
                .text_color(theme.primary)
                .accessibility_label(label)
                .disabled(disabled),
        )
}

impl ViewerShell {
    /// The open tab; `None` outside edit mode.
    pub fn edit_tab(&self) -> Option<EditTab> {
        self.editing.is_some().then_some(self.edit_tab)
    }

    /// A crop frame belongs to the Crop tab: leaving it applies a chosen one, as saving does, so
    /// nothing is pending that cannot be seen.
    pub fn set_edit_tab(&mut self, tab: EditTab, cx: &mut Context<Self>) {
        if self.editing.is_none() || tab == self.edit_tab || self.refuse_while_previewing(cx) {
            return;
        }
        if self.is_comparing() {
            self.toggle_compare(cx);
        }
        match tab {
            EditTab::Enhance | EditTab::Repair | EditTab::Stylize | EditTab::Markup => {
                self.apply_crop(cx);
                self.cropping.close();
            }
            EditTab::Crop => {
                if !self.cropping.is_active() {
                    self.cropping.toggle(self.state.size());
                }
            }
        }
        self.edit_tab = tab;
        self.repairing.forget();
        self.brush.forget();
        self.repairing.painted = false;
        cx.notify();
    }

    pub(crate) fn render_edit_panel(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let width = content_width(window);
        let named = width >= px(ICONS_ONLY);
        let tab = |id: &'static str, icon: IconName, label: &'static str, opens: EditTab| {
            let open = opens == self.edit_tab;
            let mut content = div().flex().flex_col().items_center().gap_1().child(Icon::new(icon));
            if named {
                content = content.child(div().text_xs().child(label));
            }
            let marker = div().w(px(16.)).h(px(3.)).rounded_full();
            content = content.child(if open { marker.bg(theme.primary) } else { marker });
            Button::new(id)
                .ghost()
                .h(px(56.))
                .flex_1()
                .tooltip(label)
                .selected(open)
                .child(content)
                .on_click(cx.listener(move |this, _, _, cx| this.set_edit_tab(opens, cx)))
        };
        let tabs = div()
            .flex()
            .gap_1()
            .pb_2()
            .border_b_1()
            .border_color(theme.border)
            .child(tab("edit-tab-crop", IconName::Crop, t("common.crop"), EditTab::Crop))
            .child(tab("edit-tab-enhance", IconName::Sun, t("edit.enhance"), EditTab::Enhance))
            .child(tab("edit-tab-repair", IconName::Wrench, t("edit.repair"), EditTab::Repair))
            .child(tab("edit-tab-stylize", IconName::Paintbrush, t("edit.stylize"), EditTab::Stylize));
        div().flex().flex_none().p_2().w(panel_width(window)).child(
            div()
                .id("edit-panel")
                .test_support()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_3()
                .size_full()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .text_sm()
                .child(tabs)
                .child(match self.edit_tab {
                    EditTab::Crop => self.render_crop_controls(window, cx).into_any_element(),
                    EditTab::Enhance => self.render_enhance_controls(cx).into_any_element(),
                    EditTab::Repair => self.render_repair_controls(cx).into_any_element(),
                    EditTab::Stylize => self.render_stylize_controls(window, cx).into_any_element(),
                    EditTab::Markup => self.render_markup_controls(cx).into_any_element(),
                }),
        )
    }

    /// The angle and its slider over a plain track: nothing is "filled" left of a middle zero.
    fn render_straighten(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let angle = self.straighten_angle();
        // one tick per 15 degrees, under the thumb's travel
        let ticks = div().flex().justify_between().px_2().children((0..7).map(|_| div().w(px(1.)).h(px(4.)).bg(theme.muted_foreground)));
        div()
            .id("straighten")
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().justify_between().child(t("edit.straighten")).child(format!("{angle:.0}\u{b0}")))
            .child(
                div()
                    .id("straighten-slider")
                    .test_support()
                    .child(centered_slider(&self.straighten_slider, t("edit.straighten_angle"), self.is_comparing(), cx)),
            )
            .child(ticks)
    }

    fn render_turn_buttons(&self, cx: &Context<Self>) -> impl IntoElement {
        let buttons = [
            ("turn-left", IconName::RotateCcw, t("action.rotateLeft"), Transform::RotateLeft),
            ("turn-right", IconName::RotateCw, t("action.rotateRight"), Transform::RotateRight),
            ("flip-horizontal", IconName::FlipHorizontal2, t("edit.flip_horizontal"), Transform::FlipHorizontal),
            ("flip-vertical", IconName::FlipVertical2, t("edit.flip_vertical"), Transform::FlipVertical),
        ];
        let mut row = div().flex().gap_1();
        for (id, icon, label, how) in buttons {
            row = row.child(
                Button::new(id)
                    .ghost()
                    .flex_1()
                    .icon(Icon::new(icon))
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.turn(how, cx))),
            );
        }
        row
    }

    fn render_crop_controls(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let s = self.cropping.selection();
        div()
            .id("crop-panel")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.render_straighten(cx))
            .child(t("edit.rotate"))
            .child(self.render_turn_buttons(cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("crop-apply")
                            .primary()
                            .label(t("common.crop"))
                            .disabled(!self.cropping.has_pending())
                            .on_click(cx.listener(|this, _, _, cx| this.apply_crop(cx))),
                    )
                    .child(div().text_color(muted).child(format!("{}, {}   {} x {}", s.x, s.y, s.w, s.h))),
            )
            .child(t("edit.aspect_ratio"))
            .child(self.render_ratios(window, cx))
    }

    /// The ratios as a grid; each cell draws its own shape.
    fn render_ratios(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let chosen = self.cropping.shape();
        let (w, h) = self.state.size().unwrap_or((1, 1));
        let panel = panel_width(window);
        let columns = if panel >= px(280.) { 4 } else if panel >= px(200.) { 3 } else { 2 };
        let mut grid = div().grid().grid_cols(columns).gap_1();
        for (id, key, kind) in RATIOS {
            let label = t(key);
            let ratio = kind.ratio((w, h));
            let rho = ratio.map_or(1.0, |(a, b)| a as f32 / b.max(1) as f32);
            // the longer side of the shape is SHAPE, the other never so short that it closes up
            let (sw, sh) = if rho >= 1.0 { (SHAPE, (SHAPE / rho).max(SHAPE / 3.)) } else { ((SHAPE * rho).max(SHAPE / 3.), SHAPE) };
            let shape = div().w(px(sw)).h(px(sh)).rounded_sm().border_1().border_color(theme.foreground);
            let shape = if kind == Shape::Free { shape.border_dashed() } else { shape };
            let selected = kind == chosen;
            grid = grid.child(
                Button::new(SharedString::from(format!("crop-aspect-{id}")))
                    .ghost()
                    .h_auto()
                    .min_h(px(64.))
                    .py_1()
                    .w_full()
                    .px_0()
                    .border_1()
                    .border_color(if selected { theme.primary } else { gpui_kit::transparent_black() })
                    .selected(selected)
                    .accessibility_label(label)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(div().h(px(SHAPE)).flex().items_center().child(shape))
                            // a button does not wrap its text: one line per word or hyphenated part
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .text_xs()
                                    .line_height(px(14.))
                                    .children(label.split_inclusive([' ', '-']).map(str::trim_end)),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_crop_aspect(kind, cx))),
            );
        }
        grid
    }
}
