//! Rotate and flip, from the toolbar, the hotkeys and the crop panel. Each is one step of the
//! edit, so outside edit mode it opens it; the file on disk is not touched.

use iv_i18n::tf;
use std::sync::Arc;

use gpui_kit::Context;

use iv_tools::transform::{Transform, transform};

use crate::viewer_shell::ViewerShell;

impl ViewerShell {
    pub fn turn(&mut self, how: Transform, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        if self.refuse_while_previewing(cx) {
            return;
        }
        let Some(buffer) = self.current.clone() else { return };
        let frame = self.cropping.is_active().then(|| self.cropping.frame());
        match transform(&buffer, how) {
            Ok(out) => {
                let out = Arc::new(out);
                self.commit_edit(out.clone(), cx);
                // the new picture dropped the crop frame; bring it along
                if let Some(frame) = frame
                    && self.current.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, &out))
                {
                    self.cropping.follow(frame, how);
                }
            }
            Err(e) => {
                self.state.set_notice(tf("status.cannot_rotate", &[("error", &e)]));
                cx.notify();
            }
        }
    }
}
