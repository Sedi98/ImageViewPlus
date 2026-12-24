//! The bar under the image: the filmstrip and slideshow buttons and what the file is on the left, the info panel's button in the middle,
//! zoom and full screen on the right. Buttons dispatch the same actions as the hotkeys.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    Anchor, App, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::frame::content_width;
use crate::hdr_panel::HdrButton;
use crate::shell_state::StatusPart;
use crate::toolbar::command_button;
use crate::viewer_shell::ViewerShell;

/// Window widths from which there is room for each extra.
const WITH_SLIDER: f32 = 820.;
const WITH_FILE_DETAILS: f32 = 640.;
const WITH_FIT_BUTTON: f32 = 480.;
/// The zoom list; "Fit to window" comes first.
const LEVELS: [u32; 8] = [10, 25, 50, 100, 200, 400, 800, 1600];

/// What the bottom bar shows.
pub(crate) struct BottomBar {
    pub shell: WeakEntity<ViewerShell>,
    pub focus: FocusHandle,
    pub parts: Vec<StatusPart>,
    /// 1.0 = 100%; `None` without an image.
    pub zoom: Option<f64>,
    pub slider: Entity<SliderState>,
    pub info_open: bool,
    /// For an HDR picture.
    pub hdr: Option<HdrButton>,
    /// Edit mode: only the file's details and the zoom.
    pub editing: bool,
    pub full_screen: bool,
    pub filmstrip_open: bool,
    pub slideshow: bool,
    /// The folder has other files to show.
    pub has_others: bool,
    /// Tooltips of filmstrip, slideshow, info, fit, zoom out, zoom in and full screen.
    pub tips: [SharedString; 7],
}

impl BottomBar {
    pub fn render(self, window: &Window, cx: &App) -> impl IntoElement {
        let width = content_width(window);
        let [strip_tip, show_tip, info_tip, fit_tip, out_tip, in_tip, screen_tip] = self.tips;
        let focus = &self.focus;
        let button = |id, icon, action, tip| command_button(focus, id, icon, action, tip).ghost().small();
        let no_image = self.zoom.is_none();

        let mut left = div().id("status-text").test_support().flex().flex_1().min_w_0().overflow_hidden().gap_2();
        // a note, an error or a load in progress: it needs the room the file's details take
        let noted = self.parts.iter().any(|p| matches!(p, StatusPart::Message(_)));
        let details = !noted && width >= px(WITH_FILE_DETAILS);
        for (i, part) in self
            .parts
            .into_iter()
            .filter(|part| match part {
                StatusPart::Format(_) | StatusPart::FileSize(_) => details,
                StatusPart::Dimensions(_) => !noted && width >= px(WITH_FIT_BUTTON),
                StatusPart::Position(_) | StatusPart::Frame(_) | StatusPart::Message(_) => true,
            })
            .enumerate()
        {
            if i > 0 {
                left = left.child(div().flex_none().text_color(cx.theme().border).child("|"));
            }
            left = left.child(match part {
                // the only part that gives way; the tooltip has the whole of it
                StatusPart::Message(text) => {
                    let full = SharedString::from(text.clone());
                    div()
                        .id("status-message")
                        .test_support()
                        .min_w_0()
                        .truncate()
                        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                        .child(text)
                        .into_any_element()
                }
                StatusPart::Format(t) | StatusPart::Dimensions(t) | StatusPart::FileSize(t) | StatusPart::Position(t) | StatusPart::Frame(t) => {
                    div().flex_none().child(t).into_any_element()
                }
            });
        }

        let show_icon = if self.slideshow { IconName::Pause } else { IconName::MonitorPlay };
        let buttons = div()
            .flex()
            .flex_none()
            .gap_1()
            .child(
                button("bottom-filmstrip", IconName::GalleryThumbnails, "filmstrip", strip_tip)
                    .selected(self.filmstrip_open)
                    .disabled(no_image),
            )
            .child(
                button("bottom-slideshow", show_icon, "slideshow", show_tip)
                    .selected(self.slideshow)
                    .disabled(!self.slideshow && (no_image || !self.has_others)),
            );
        let viewing = !self.editing;
        let left = div().flex().flex_1().min_w_0().items_center().gap_2().children(viewing.then_some(buttons)).child(left);

        let info = button("bottom-info", IconName::Info, "imageInfo", info_tip).selected(self.info_open);

        let percent: SharedString = match self.zoom {
            Some(f) => format!("{}%", (f * 100.0).round()).into(),
            None => "-".into(),
        };
        let shell = self.shell.clone();
        let menu_focus = self.focus.clone();
        let levels = Button::new("bottom-zoom-level")
            .ghost()
            .small()
            .label(percent)
            .tooltip(t("bar.zoom_level"))
            .dropdown_caret(true)
            .disabled(no_image)
            // grows upwards, out of the bar
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |popup: PopupMenu, window, _| {
                let mut popup = popup
                    .action_context(menu_focus.clone())
                    .scrollable(true)
                    .max_h(window.viewport_size().height - px(80.));
                if let Some(fit) = crate::actions::action("fitToWindow") {
                    popup = popup.menu(t("action.fitToWindow"), fit).separator();
                }
                for level in LEVELS {
                    let shell = shell.clone();
                    popup = popup.item(PopupMenuItem::new(format!("{level}%")).on_click(move |_, _, cx| {
                        shell.update(cx, |t, cx| t.zoom_to(f64::from(level) / 100.0, cx)).ok();
                    }));
                }
                popup
            });

        let mut right = div().flex().flex_1().justify_end().items_center().gap_1();
        right = right.children(self.hdr.map(HdrButton::render));
        if width >= px(WITH_FIT_BUTTON) {
            right = right.child(button("bottom-fit", IconName::Scan, "fitToWindow", fit_tip).disabled(no_image));
        }
        right = right
            .child(levels)
            .child(button("bottom-zoom-out", IconName::Minus, "zoomOut", out_tip).disabled(no_image));
        if width >= px(WITH_SLIDER) {
            right = right.child(
                div()
                    .id("bottom-slider")
                    .test_support()
                    .w(px(120.))
                    .child(Slider::new(&self.slider).accessibility_label(t("bar.zoom")).disabled(no_image)),
            );
        }
        let screen_icon = if self.full_screen { IconName::Minimize2 } else { IconName::Maximize2 };
        right = right
            .child(button("bottom-zoom-in", IconName::Plus, "zoomIn", in_tip).disabled(no_image))
            .children(viewing.then(|| button("bottom-full-screen", screen_icon, "fullScreen", screen_tip)));

        div().id("status").test_support().child(
            StatusBar::new().child(
                div().flex().flex_1().min_w_0().items_center().gap_2().child(left).children(viewing.then_some(info)).child(right),
            ),
        )
    }
}
