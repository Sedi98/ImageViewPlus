//! Commands on the file on screen: delete (to the recycle bin), copy the image, show in the file
//! manager.

use iv_i18n::{t, tf};
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::{AppContext as _, AsyncApp, ClipboardItem, Context, Image, ImageFormat, WeakEntity, Window};

use crate::viewer_shell::{ViewerShell, file_name};

const TRASHED: &str = if cfg!(windows) { "delete.to_recycle_bin" } else { "delete.to_trash" };

impl ViewerShell {
    /// Ask, then move the file on screen to the recycle bin.
    pub fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        // the path is fixed now: the dialog must delete what it names
        let Some(path) = self.current_file().map(Path::to_path_buf) else { return };
        self.stop_slideshow(cx);
        let shell = cx.entity().downgrade();
        let title = tf("delete.title", &[("name", &file_name(&path))]);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (shell, path) = (shell.clone(), path.clone());
            dialog
                .confirm()
                .title(title.clone())
                .description(t(TRASHED))
                .button_props(DialogButtonProps::default().ok_text(t("common.delete")).ok_variant(ButtonVariant::Danger).cancel_text(t("common.cancel")))
                .on_ok(move |_, _, cx| {
                    shell.update(cx, |this, cx| this.delete_file(path.clone(), cx)).ok();
                    true
                })
        });
    }

    fn delete_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let trash = self.trash.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let target = path.clone();
            let outcome = cx.background_spawn(async move { trash.trash(&target) }).await;
            this.update(cx, |this, cx| match outcome {
                Ok(()) => this.forget_file(&path, cx),
                Err(e) => {
                    this.state.set_notice(tf("status.cannot_delete", &[("name", &file_name(&path)), ("error", &e)]));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Copy the shown image (with its crop or resize) to the clipboard as PNG.
    pub fn copy_image(&mut self, cx: &mut Context<Self>) {
        if self.refuse_while_previewing(cx) {
            return;
        }
        let Some(image) = self.current.clone() else { return };
        let shown = self.displayed(&image);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let png = cx
                .background_spawn(async move {
                    iv_codecs::encode(&*shown.image(&image)?, iv_codecs::SaveFormat::Png, iv_codecs::JPEG_QUALITY, None)
                })
                .await;
            this.update(cx, |this, cx| {
                match png {
                    Ok(bytes) => {
                        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes)));
                        this.state.set_notice(t("status.copied_image"));
                    }
                    Err(e) => this.state.set_notice(tf("status.cannot_copy", &[("error", &e)])),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn show_in_explorer(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.current_file() {
            cx.reveal_path(path);
        }
    }
}
