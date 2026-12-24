//! The controls of the Stylize tab: every filter as a small picture of what it does.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _};
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, SharedString, Styled as _,
    StyledImage as _, TestSupportExt as _, Window, div, img, px,
};

use iv_tools::stylize::Filter;

use crate::edit_panel::panel_width;
use crate::viewer_shell::ViewerShell;

/// Side of a filter's picture.
const TILE: f32 = 60.;
/// Rows shown when the section shows less.
const FEW_ROWS: usize = 2;

/// Columns that leave every picture its full width: the cells are what the panel's and the
/// section's padding leave over.
fn columns(window: &Window) -> u16 {
    let panel = panel_width(window);
    if panel >= px(312.) { 4 } else if panel >= px(250.) { 3 } else { 2 }
}

/// Key of the name shown under a filter; [`Filter::name`] stays its id.
fn text_key(filter: Filter) -> &'static str {
    match filter {
        Filter::Original => "common.original",
        Filter::Crisp => "filter.crisp",
        Filter::Amber => "filter.amber",
        Filter::Glow => "filter.glow",
        Filter::Toasty => "filter.toasty",
        Filter::Soft => "filter.soft",
        Filter::Airy => "filter.airy",
        Filter::Lagoon => "filter.lagoon",
        Filter::Midnight => "filter.midnight",
        Filter::Mono => "filter.mono",
        Filter::MonoBlue => "filter.mono_blue",
        Filter::MonoSepia => "filter.mono_sepia",
        Filter::MonoHard => "filter.mono_hard",
        Filter::Deep => "filter.deep",
        Filter::Matte => "filter.matte",
        Filter::Faded => "filter.faded",
    }
}

impl ViewerShell {
    pub(crate) fn render_stylize_controls(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let shell = cx.entity().downgrade();
        let sections = Accordion::new("stylize-sections")
            .on_toggle_click(move |open, _, cx| {
                let open = open.contains(&0);
                shell
                    .update(cx, |this, cx| {
                        this.stylizing.open = open;
                        cx.notify();
                    })
                    .ok();
            })
            .item(|item| {
                item.icon(Icon::new(IconName::Blend))
                    .title(t("filter.title"))
                    .open(self.stylizing.open)
                    .child(self.render_filters(window, cx))
            });
        div()
            .id("stylize-panel")
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            // the accordion fills its parent: this one is as tall as the section is
            .child(div().flex_none().child(sections))
    }

    fn render_filters(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let columns = columns(window);
        let chosen = self.filter();
        let images = self.stylizing.tiles.as_ref().map(|t| t.images.as_slice()).unwrap_or_default();
        let shown = if self.stylizing.all { Filter::ALL.len() } else { usize::from(columns) * FEW_ROWS };
        let mut grid = div().grid().grid_cols(columns).gap_1();
        for (i, filter) in Filter::ALL.into_iter().enumerate().take(shown) {
            let name = filter.name();
            let shown_name = t(text_key(filter));
            let selected = filter == chosen;
            let mut frame = div()
                .size(px(TILE))
                .overflow_hidden()
                .rounded(theme.radius)
                .border_2()
                .border_color(if selected { theme.primary } else { theme.transparent });
            frame = match images.get(i) {
                Some(image) => frame.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover)),
                // not made yet
                None => frame.bg(theme.muted),
            };
            let label = div()
                .flex()
                .flex_col()
                .items_center()
                .text_xs()
                .line_height(px(14.))
                // a button does not wrap its text: one line per word
                .children(shown_name.split(' '));
            let label = if selected { label.font_weight(FontWeight::SEMIBOLD) } else { label };
            grid = grid.child(
                Button::new(SharedString::from(format!("filter-{name}")))
                    .ghost()
                    .h(px(TILE + 40.))
                    .w_full()
                    .px_0()
                    .selected(selected)
                    .disabled(self.is_comparing())
                    .accessibility_label(shown_name)
                    // the name under a picture starts at the same height, one line or two
                    .child(div().h_full().flex().flex_col().items_center().pt_1().gap_1().child(frame).child(label))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_filter(filter, cx))),
            );
        }
        let all = self.stylizing.all;
        let (more, icon) = if all { ("common.less", IconName::ChevronUp) } else { ("common.more", IconName::ChevronDown) };
        div().flex().flex_col().gap_2().child(grid).child(
            Button::new("filters-more")
                .ghost()
                .label(t(more))
                .icon(Icon::new(icon))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stylizing.all = !this.stylizing.all;
                    cx.notify();
                })),
        )
    }
}
