//! The commands in the title bar: Edit, Rotate, Delete, Print and "..." on the left, the file name in the
//! middle. Buttons dispatch the same actions as the hotkeys, to the
//! viewer's focus, so there is one path per command.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{Disableable as _, Icon, TitleBar};
use gpui_kit::{
    FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    Styled as _, TestSupportExt as _, Window, div, px,
};

use crate::frame::{content_width, system_draws_the_buttons};
use crate::menu::MenuEntry;

/// Height of the title bar with the commands; side sheets start below it.
pub(crate) const HEIGHT: Pixels = px(48.);
/// What the title bar itself takes of the width: its left padding and the window buttons.
const TITLE_BAR_OWN: f32 = 114.;
/// What the bar keeps where it draws no window buttons: its padding and as much on the right.
const PADDING_ONLY: f32 = 24.;

/// Width of the title bar that is not for the program to fill.
pub(crate) fn title_bar_own(window: &Window) -> Pixels {
    px(if system_draws_the_buttons(window) { PADDING_ONLY } else { TITLE_BAR_OWN })
}

/// Below this window width the buttons lose their text and the name is no longer centred.
const NARROW: f32 = 700.;
/// The window buttons take this much more room on the right than the bar's padding on the left;
/// making the left side this much wider than the right keeps the name centred in the window.
const CENTRING_BASIS: f32 = 90.;

/// What the toolbar shows.
pub(crate) struct Toolbar {
    pub focus: FocusHandle,
    pub file_name: Option<SharedString>,
    /// An image is on screen.
    pub has_image: bool,
    /// The image on screen is a file that can be acted on.
    pub has_file: bool,
    /// Tooltip text of Edit, Rotate, Delete and Print, with the user's hotkeys.
    pub tips: [SharedString; 4],
    pub more: Vec<MenuEntry>,
}

impl Toolbar {
    pub fn render(self, window: &Window) -> impl IntoElement {
        let narrow = content_width(window) < px(NARROW);
        let [edit_tip, rotate_tip, delete_tip, print_tip] = self.tips;
        let focus = &self.focus;
        let button = |id, icon, action, tip| command_button(focus, id, icon, action, tip);

        let edit = button("toolbar-edit", IconName::Pencil, "cropImage", edit_tip)
            .disabled(!self.has_image);
        let edit = if narrow { edit } else { edit.label(t("common.edit")) };

        let left = div()
            .id("toolbar")
            .test_support()
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .child(edit)
            .child(button("toolbar-rotate", IconName::RotateCw, "rotateRight", rotate_tip).ghost().disabled(!self.has_image))
            .child(button("toolbar-delete", IconName::Trash, "deleteImage", delete_tip).ghost().disabled(!self.has_file))
            .child(button("toolbar-print", IconName::Printer, "printImage", print_tip).ghost().disabled(!self.has_image))
            .child(menu_button(
                Button::new("toolbar-more").ghost().icon(Icon::new(IconName::Ellipsis)).tooltip(t("common.more")),
                self.more,
                self.focus.clone(),
            ));

        let name = div()
            .min_w_0()
            .truncate()
            .px_2()
            .text_sm()
            .children(self.file_name);

        let mut left = div().flex().flex_1().child(left);
        // nothing to make up for where no window buttons are drawn
        if !narrow && !system_draws_the_buttons(window) {
            left = left.flex_basis(px(CENTRING_BASIS));
        }

        TitleBar::new().h(HEIGHT).child(
            div()
                .flex()
                // the bar grows with its content: only a fixed width makes a long name be cut
                // instead of pushing the window buttons out of the window
                .w(content_width(window) - title_bar_own(window))
                .items_center()
                .child(left)
                .child(name)
                // as wide as the other side, so the name stays in the middle
                .child(div().flex().flex_1()),
        )
    }
}

/// A button that runs the action `action` (an `iv_keys::ACTIONS` id), as its hotkey does.
pub(crate) fn command_button(
    focus: &FocusHandle,
    id: &'static str,
    icon: IconName,
    action: &'static str,
    tip: SharedString,
) -> Button {
    let focus = focus.clone();
    Button::new(id).icon(Icon::new(icon)).tooltip(tip).on_click(move |_, window, cx| {
        if let Some(action) = crate::actions::action(action) {
            // focus first: Space must not press this button again
            focus.focus(window, cx);
            window.dispatch_action(action, cx);
        }
    })
}

/// `trigger` opening `entries`.
pub(crate) fn menu_button(
    trigger: Button,
    entries: Vec<MenuEntry>,
    focus: FocusHandle,
) -> impl IntoElement {
    trigger.dropdown_menu(move |popup: PopupMenu, window, _| {
        // the menu scrolls rather than leaving a small window
        let mut popup = popup.action_context(focus.clone()).scrollable(true).max_h(window.viewport_size().height - px(80.));
        for entry in &entries {
            popup = match entry {
                MenuEntry::Separator => popup.separator(),
                MenuEntry::Action { id, label } => match crate::actions::action(id) {
                    Some(a) => popup.menu(label.clone(), a),
                    None => popup,
                },
            };
        }
        popup
    })
}
