//! Side panel with what is known about the image on screen.

use iv_i18n::t;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, div, px,
};

use crate::shell_state::FileInfo;

/// What the panel shows.
pub(crate) struct InfoPanel {
    pub name: Option<String>,
    pub folder: Option<String>,
    pub file: Option<FileInfo>,
    pub dimensions: Option<(u32, u32)>,
}

impl InfoPanel {
    /// Label and value of each known fact.
    fn rows(self) -> Vec<(&'static str, String)> {
        let (format, size) = match self.file {
            Some(f) => (Some(f.format.clone()).filter(|t| !t.is_empty()), Some(f.size_text())),
            None => (None, None),
        };
        [
            (t("info.name"), self.name),
            (t("info.folder"), self.folder),
            (t("info.format"), format),
            (t("info.dimensions"), self.dimensions.map(|(w, h)| format!("{w} x {h}"))),
            (t("info.file_size"), size),
        ]
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?)))
        .collect()
    }

    pub fn render(self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let rows = self.rows();
        let mut panel = div()
            .id("info-panel")
            .test_support()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(260.))
            .p_3()
            .border_l_1()
            .border_color(theme.border)
            .child(t("info.title"));
        if rows.is_empty() {
            panel = panel.child(div().text_color(theme.muted_foreground).child(t("common.no_image")));
        }
        for (label, value) in rows {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_xs().text_color(theme.muted_foreground).child(label))
                    .child(div().text_sm().child(value)),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_facts_get_a_row() {
        let cropped = InfoPanel {
            name: Some("a.png (cropped)".into()),
            folder: None,
            file: None,
            dimensions: Some((3, 2)),
        };
        let labels: Vec<_> = cropped.rows().into_iter().map(|r| r.0).collect();
        assert_eq!(labels, ["Name", "Dimensions"]);
    }
}
