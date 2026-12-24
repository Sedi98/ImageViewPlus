//! Edit mode of the shell: the session with its history, undo, redo, revert, compare and the
//! question before unsaved changes are lost. The pixels on screen differ from the disk only while
//! a session is open.

use iv_i18n::{t, tf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::{Context, Window};

use iv_core::PixelBuffer;
use iv_tools::history::History;

use crate::edit_panel::EditTab;
use crate::shell_state::FileInfo;
use crate::viewer_shell::{Playback, ViewerShell};

/// Bytes of snapshots the history keeps before it forgets the oldest steps.
const HISTORY_BUDGET: usize = 512 * 1024 * 1024;

pub(crate) struct EditSession {
    history: History<Arc<PixelBuffer>>,
    /// Format and size of the original, when it is a file as it lies on disk.
    file: Option<FileInfo>,
    /// The original's animation, put aside while the screen shows an edited still.
    playback: Option<Playback>,
    was_playing: bool,
    comparing: bool,
}

/// What the edit bar needs to know.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditStatus {
    /// The picture differs from the original: there is something to compare and revert.
    pub changed: bool,
    /// There are changes that are not on disk.
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub comparing: bool,
}

impl ViewerShell {
    /// `None` outside edit mode.
    pub fn edit_status(&self) -> Option<EditStatus> {
        self.editing.as_ref().map(|s| EditStatus {
            changed: !s.history.is_original(),
            dirty: s.history.is_dirty(),
            can_undo: s.history.can_undo(),
            can_redo: s.history.can_redo(),
            comparing: s.comparing,
        })
    }

    /// Open edit mode on the shown image. `false` when there is none, or another is on its way.
    pub fn enter_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editing.is_some() {
            return true;
        }
        let Some(current) = self.current.clone() else { return false };
        if self.pending.is_some() {
            return false;
        }
        self.stop_slideshow(cx);
        let was_playing = self.pause();
        self.info_open = false;
        self.edit_tab = EditTab::Crop;
        if self.picking.is_active() {
            self.picking.toggle();
        }
        let bytes = current.data().len();
        self.editing = Some(EditSession {
            history: History::new(current, bytes, HISTORY_BUDGET),
            file: self.state.file().cloned(),
            playback: None,
            was_playing,
            comparing: false,
        });
        if !self.cropping.is_active() {
            self.cropping.toggle(self.state.size());
        }
        cx.notify();
        true
    }

    /// The Edit button and its hotkey.
    pub fn toggle_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            self.leave_editing(|_, _, _| {}, window, cx);
        } else {
            self.enter_edit(cx);
        }
    }

    /// `out` is the next step: the one way an edit reaches the screen.
    pub(crate) fn commit_edit(&mut self, out: Arc<PixelBuffer>, cx: &mut Context<Self>) {
        if !self.enter_edit(cx) {
            return;
        }
        if let Some(session) = &mut self.editing {
            let bytes = out.data().len();
            session.history.push(out, bytes);
        }
        self.present(cx);
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.editing.as_mut().is_some_and(|s| s.history.undo()) {
            self.present(cx);
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if self.editing.as_mut().is_some_and(|s| s.history.redo()) {
            self.present(cx);
        }
    }

    pub fn revert(&mut self, cx: &mut Context<Self>) {
        if self.editing.as_mut().is_some_and(|s| s.history.revert()) {
            self.present(cx);
        }
    }

    /// Show the original in place of the edited picture, and back. Only the screen changes.
    pub fn toggle_compare(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        let (Some(session), Some(surface)) = (&mut self.editing, &self.surface) else { return };
        if !session.comparing && session.history.is_original() {
            return;
        }
        session.comparing = !session.comparing;
        let shown = if session.comparing { session.history.original() } else { session.history.current() };
        if surface.borrow_mut().replace_image(shown.clone()).is_ok() {
            if let Some(peak) = self.peak {
                surface.borrow_mut().set_measured_peak(peak);
            }
            cx.notify();
        }
    }

    pub(crate) fn is_comparing(&self) -> bool {
        self.editing.as_ref().is_some_and(|s| s.comparing)
    }

    /// Put the history's current step on screen.
    fn present(&mut self, cx: &mut Context<Self>) {
        // an edited still replaces the animation: keep it for the way back
        let playing = self.animation.take();
        let Some(session) = &mut self.editing else { return };
        session.comparing = false;
        if playing.is_some() {
            session.playback = playing;
        }
        let buffer = session.history.current().clone();
        let original = session.history.is_original();
        let file = session.file.clone();
        let name = self.state.file_name().unwrap_or("image").to_owned();
        self.place_image(&name, buffer, true, cx);
        // every step is read at the file's brightness: an edit must not be tone mapped away
        if let (Some(peak), Some(surface)) = (self.peak, &self.surface) {
            surface.borrow_mut().set_measured_peak(peak);
        }
        if !original {
            return;
        }
        if let Some(file) = file {
            self.state.set_file(file);
        }
        if let Some(playback) = self.editing.as_mut().and_then(|s| s.playback.take()) {
            self.animation = Some(playback);
            self.show_frame(cx);
        }
    }

    /// Close edit mode; changes that were not saved are gone.
    pub(crate) fn end_edit(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        self.straightening.forget();
        self.enhancing.forget();
        self.stylizing.tool.forget();
        self.repairing.forget();
        self.brush.forget();
        self.marking.forget();
        let Some(session) = &mut self.editing else { return };
        if !session.history.is_original() {
            while session.history.undo() {}
            self.present(cx);
        } else if session.comparing {
            self.toggle_compare(cx);
        }
        let was_playing = self.editing.take().is_some_and(|s| s.was_playing);
        self.cropping.close();
        if was_playing {
            self.toggle_play(cx);
        }
        cx.notify();
    }

    /// The image of the session was replaced or removed from outside: forget the session.
    pub(crate) fn drop_edit(&mut self) {
        self.straightening.forget();
        self.enhancing.forget();
        self.stylizing.tool.forget();
        self.repairing.forget();
        self.brush.forget();
        self.marking.forget();
        if self.editing.take().is_some() {
            self.cropping.close();
        }
    }

    /// The shown image was written elsewhere. `true` when that was the step on screen.
    pub(crate) fn edit_saved(&mut self, saved: &Arc<PixelBuffer>) -> bool {
        match &mut self.editing {
            Some(s) if Arc::ptr_eq(s.history.current(), saved) => {
                s.history.mark_saved();
                true
            }
            _ => false,
        }
    }

    /// The pixels of the file as the session opened it.
    pub(crate) fn edit_original(&self) -> Option<Arc<PixelBuffer>> {
        self.editing.as_ref().map(|s| s.history.original().clone())
    }

    /// The file was overwritten with something older than the step on screen.
    pub(crate) fn edit_outdated(&mut self) {
        if let Some(s) = &mut self.editing {
            s.history.forget_saved();
        }
    }

    /// Leave edit mode, then do `then`. Unsaved changes are asked about first. Outside edit mode
    /// `then` just runs.
    pub(crate) fn leave_editing(
        &mut self,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.edit_status().is_some_and(|s| s.dirty) {
            self.end_edit(cx);
            then(self, window, cx);
            return;
        }
        if window.has_active_dialog(cx) {
            return;
        }
        let shell = cx.entity().downgrade();
        let then = Rc::new(then);
        let title = tf("discard.title", &[("name", &self.state.file_name().unwrap_or(t("common.image")))]);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (shell, then) = (shell.clone(), then.clone());
            dialog
                .confirm()
                .title(title.clone())
                .description(t("discard.message"))
                .button_props(
                    DialogButtonProps::default().ok_text(t("discard.ok")).ok_variant(ButtonVariant::Danger).cancel_text(t("discard.cancel")),
                )
                .on_ok(move |_, window, cx| {
                    shell
                        .update(cx, |this, cx| {
                            this.end_edit(cx);
                            // after the dialog has given the focus back to what may be gone
                            let keys = this.focus_handle();
                            window.defer(cx, move |window, cx| keys.focus(window, cx));
                            then(this, window, cx);
                        })
                        .ok();
                    true
                })
        });
    }

    /// Whether the window may close now; asks first when changes would be lost.
    pub(crate) fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.edit_status().is_some_and(|s| s.dirty) {
            return true;
        }
        self.leave_editing(|_, window, _| window.remove_window(), window, cx);
        false
    }
}
