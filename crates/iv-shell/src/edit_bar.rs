//! The title bar in edit mode: Back, compare, Revert, Undo, Redo and markup on the left, the file
//! name in the middle, "..." and the Save menu on the right.

use iv_i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, TitleBar};
use gpui_kit::{
    FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, WeakEntity, Window, div, px, rems,
};

use crate::frame::content_width;
use crate::edit_panel::EditTab;
use crate::editing::EditStatus;
use crate::menu::MenuEntry;
use crate::toolbar::{HEIGHT, command_button, menu_button, title_bar_own};
use crate::viewer_shell::ViewerShell;

/// Below this window width the text buttons become icons.
const NARROW: f32 = 700.;
/// Below this one there is no room for the file name between the buttons.
const NAMELESS: f32 = 450.;

/// What the edit bar shows.
pub(crate) struct EditBar {
    pub shell: WeakEntity<ViewerShell>,
    pub focus: FocusHandle,
    pub file_name: Option<SharedString>,
    pub status: EditStatus,
    /// Markup is open.
    pub marking: bool,
    /// Tooltips of Back, Undo and Redo, with the user's hotkeys.
    pub tips: [SharedString; 3],
    pub more: Vec<MenuEntry>,
    pub save: Vec<MenuEntry>,
}

impl EditBar {
    pub fn render(self, window: &Window) -> impl IntoElement {
        let narrow = content_width(window) < px(NARROW);
        let [back_tip, undo_tip, redo_tip] = self.tips;
        let status = self.status;
        let focus = &self.focus;

        // a pressed button must not keep the keys: it may be gone the next moment
        let shell = self.shell.clone();
        let keys = self.focus.clone();
        let back = Button::new("edit-back")
            .ghost()
            .icon(Icon::new(IconName::ArrowLeft))
            .tooltip(back_tip)
            .on_click(move |_, window, cx| {
                keys.focus(window, cx);
                shell.update(cx, |t, cx| t.leave_editing(|_, _, _| {}, window, cx)).ok();
            });
        let shell = self.shell.clone();
        let keys = self.focus.clone();
        let compare = Button::new("edit-compare")
            .ghost()
            .icon(Icon::new(IconName::Columns2))
            .tooltip(t("bar.compare"))
            .selected(status.comparing)
            .disabled(!status.changed)
            .on_click(move |_, window, cx| {
                keys.focus(window, cx);
                shell.update(cx, |t, cx| t.toggle_compare(cx)).ok();
            });
        let shell = self.shell.clone();
        let keys = self.focus.clone();
        let revert = Button::new("edit-revert")
            .ghost()
            .tooltip(t("bar.revert_tip"))
            .disabled(!status.changed)
            .on_click(move |_, window, cx| {
                keys.focus(window, cx);
                shell.update(cx, |t, cx| t.revert(cx)).ok();
            });
        let revert = if narrow { revert.icon(Icon::new(IconName::RotateCcw)) } else { revert.label(t("bar.revert")) };

        let mut left = div()
            .id("edit-toolbar")
            .test_support()
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .child(back)
            .child(compare)
            .child(revert)
            .child(command_button(focus, "edit-undo", IconName::Undo2, "undo", undo_tip).ghost().disabled(!status.can_undo))
            .child(command_button(focus, "edit-redo", IconName::Redo2, "redo", redo_tip).ghost().disabled(!status.can_redo));
        let shell = self.shell.clone();
        let keys = self.focus.clone();
        let marking = self.marking;
        left = left.child(
            Button::new("edit-markup")
                .ghost()
                .icon(Icon::new(IconName::PenLine))
                .tooltip(t("bar.markup"))
                .selected(marking)
                .on_click(move |_, window, cx| {
                    keys.focus(window, cx);
                    let tab = if marking { EditTab::Crop } else { EditTab::Markup };
                    shell.update(cx, |t, cx| t.set_edit_tab(tab, cx)).ok();
                }),
        );

        let save = Button::new("edit-save").tooltip(t("common.save"));
        // no room for a caret beside the icon
        let save = if narrow {
            save.icon(Icon::new(IconName::Save))
        } else {
            save.icon(Icon::new(IconName::Save)).label(t("common.save")).dropdown_caret(true)
        };
        let right = div()
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .pr_2()
            .child(menu_button(
                Button::new("edit-more").ghost().icon(Icon::new(IconName::Ellipsis)).tooltip(t("common.more")),
                self.more,
                self.focus.clone(),
            ))
            .child(menu_button(save, self.save, self.focus.clone()));

        let inset = if window.is_fullscreen() { rems(0.75).to_pixels(window.rem_size()) } else { px(0.) };
        TitleBar::new().h(HEIGHT).child(
            div()
                .flex()
                // as in the viewing toolbar: a fixed width makes a long name be cut
                .w(content_width(window) - title_bar_own(window) - inset)
                .items_center()
                .child(div().flex().flex_1().child(left))
                .children(
                    self.file_name
                        .filter(|_| content_width(window) >= px(NAMELESS))
                        .map(|name| div().min_w_0().truncate().px_2().text_sm().child(name)),
                )
                .child(div().flex().flex_1().justify_end().child(right)),
        )
    }
}
