//! Saving the shown picture: "Save as" to a new file, and "Save" over the file it was edited
//! from, which asks first and refuses what would lose something.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::{AppContext as _, AsyncApp, AsyncWindowContext, Context, IntoElement, SharedString, WeakEntity, Window};

use iv_codecs::{JPEG_QUALITY, SaveFormat};
use iv_core::{PixelBuffer, PixelFormat};

use crate::displayed::Displayed;
use crate::save_panel::{SaveChoice, SavePanel};
use crate::saving::{same_file, save_file_name, write_atomic};
use crate::viewer_shell::{ViewerShell, file_name};

/// Which format a write takes.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// "Save as": the one the name asked for, and the JPEG quality chosen.
    New(SaveFormat, u8),
    /// "Save": the one the file has, checked again against what is there now.
    Over,
}

impl ViewerShell {
    /// Ask where to write the shown image (crops and resizes exist only in memory, so this is how
    /// they reach a disk): first the format and quality, then the place. An extension typed there
    /// wins over the format chosen here; a photo's EXIF goes along.
    pub fn save_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        if self.refuse_while_previewing(cx) {
            return;
        }
        // what the crop frame shows is what gets saved
        if !self.saving && self.pending.is_none() {
            self.apply_crop(cx);
        }
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(image) = self.current.clone() else { return };
        let source = self.current_file().map(Path::to_path_buf);
        // taken now: by the time the dialog answers, another file may be on screen
        let screen = self.screen_of(&image);
        let dir = source.as_deref().and_then(Path::parent).map_or_else(std::env::temp_dir, Path::to_path_buf);
        let name = self.state.file_name().unwrap_or("image").to_owned();
        // an edit must not propose to replace the file it was made from
        let mark = if self.editing.is_some() {
            " (edited)"
        } else if screen.hdr_file {
            // nor an 8-bit copy the HDR file it was taken from
            " (SDR)"
        } else {
            ""
        };
        let choice = self.save_choice;
        let panel = cx.new(|cx| SavePanel::new(choice, cx));
        let title = "Save image as".to_owned();
        self.ask(title, panel.clone(), "Choose file\u{2026}", window, cx, move |this, _, cx| {
            let choice = panel.read(cx).choice;
            this.save_choice = choice;
            let suggested = save_file_name(&name, mark, extension_of(choice.format), source.as_deref());
            this.choose_destination(choice, dir.clone(), &suggested, image.clone(), screen, source.clone(), cx);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn choose_destination(
        &mut self,
        choice: SaveChoice,
        dir: PathBuf,
        suggested: &str,
        image: Arc<PixelBuffer>,
        screen: Screen,
        source: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let destination = cx.prompt_for_new_path(&dir, Some(suggested));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let chosen = match destination.await {
                Ok(Ok(Some(path))) => named(path, choice.format),
                Ok(Ok(None)) => return,
                _ => Err("cannot ask where to save the image".to_owned()),
            };
            this.update(cx, |this, cx| match chosen {
                Ok((path, format)) => this.write(path, Target::New(format, choice.quality), image, screen, source, cx),
                Err(e) => this.save_failed(&e, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Write the edit over the file it came from. Outside edit mode, and for a picture that is no
    /// file, there is nothing to write over: that is "Save as".
    pub fn save_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        let (true, Some(path)) = (self.editing.is_some(), self.current_file().map(Path::to_path_buf)) else {
            self.save_image(window, cx);
            return;
        };
        if self.saving || self.pending.is_some() || window.has_active_dialog(cx) {
            return;
        }
        if self.refuse_while_previewing(cx) {
            return;
        }
        self.apply_crop(cx);
        let (Some(status), Some(image), Some(original)) = (self.edit_status(), self.current.clone(), self.edit_original())
        else {
            return;
        };
        if !status.dirty {
            self.state.set_notice("No changes to save");
            cx.notify();
            return;
        }
        self.saving = true;
        let hdr = original.format() != PixelFormat::Rgba8;
        cx.spawn_in(window, async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
            let file = path.clone();
            let checked = cx
                .background_spawn(async move {
                    if hdr {
                        return Err(RANGE_LOST.to_owned());
                    }
                    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
                    iv_codecs::overwrite_format(&bytes).map(|_| ())
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                // the answer is about a file that may no longer be the one on screen
                if this.editing.is_none() || this.current_file() != Some(&path) || window.has_active_dialog(cx) {
                    return;
                }
                match checked {
                    Ok(()) => this.confirm_overwrite(path, image, window, cx),
                    Err(reason) => this.refuse_overwrite(&path, &reason, window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn confirm_overwrite(&mut self, path: PathBuf, image: Arc<PixelBuffer>, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Save over \"{}\"?", file_name(&path));
        let text = "The original file is replaced. This cannot be undone.";
        self.ask(title, SharedString::from(text), "Save", window, cx, move |this, _, cx| {
            let screen = this.screen_of(&image);
            this.write(path.clone(), Target::Over, image.clone(), screen, Some(path.clone()), cx);
        });
    }

    fn refuse_overwrite(&mut self, path: &Path, reason: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Cannot save over \"{}\"", file_name(path));
        let text = format!("The file is kept as it is: {reason}. You can save a copy instead.");
        self.ask(title, SharedString::from(text), "Save as\u{2026}", window, cx, |this, window, cx| this.save_image(window, cx));
    }

    /// A dialog with one action beside Cancel. The keys go back to the image either way.
    fn ask(
        &mut self,
        title: String,
        body: impl IntoElement + Clone + 'static,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let shell = cx.entity().downgrade();
        let keys = self.focus_handle();
        let then = std::rc::Rc::new(then);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (shell, then, keys) = (shell.clone(), then.clone(), keys.clone());
            dialog
                .confirm()
                .title(title.clone())
                .description(body.clone())
                .button_props(DialogButtonProps::default().ok_text(action).ok_variant(ButtonVariant::Primary))
                .on_ok(move |_, window, cx| {
                    // after the dialog has closed and given the focus back to what may be gone;
                    // the action may open a dialog of its own, which this one must not take along
                    let (shell, then, keys) = (shell.clone(), then.clone(), keys.clone());
                    window.defer(cx, move |window, cx| {
                        keys.focus(window, cx);
                        shell.update(cx, |this, cx| then(this, window, cx)).ok();
                    });
                    true
                })
        });
    }

    /// Encode and write on a worker thread.
    fn write(
        &mut self,
        path: PathBuf,
        target: Target,
        image: Arc<PixelBuffer>,
        screen: Screen,
        source: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (file, pixels) = (path.clone(), image.clone());
            let outcome = cx
                .background_spawn(async move {
                    // "Save as" may name the source itself: that is a save over it, with the same
                    // things to lose (the system's "replace?" does not say so)
                    let onto_source = source.as_deref().is_some_and(|source| same_file(source, &file));
                    let original = source.map(std::fs::read);
                    let (format, quality, original) = match (target, original) {
                        (Target::New(format, quality), Some(Ok(bytes))) => {
                            if onto_source {
                                // the file's own bytes do not tell: an 8-bit PNG can be HDR
                                if screen.hdr_file {
                                    return Err(RANGE_LOST.to_owned());
                                }
                                iv_codecs::overwrite_format(&bytes)?;
                            }
                            (format, quality, Some(bytes))
                        }
                        (Target::New(..), Some(Err(e))) if onto_source => return Err(e.to_string()),
                        (Target::New(format, quality), _) => (format, quality, None),
                        (Target::Over, Some(Ok(bytes))) => (iv_codecs::overwrite_format(&bytes)?, JPEG_QUALITY, Some(bytes)),
                        (Target::Over, Some(Err(e))) => return Err(e.to_string()),
                        (Target::Over, None) => return Err("there is no file to save over".to_owned()),
                    };
                    write_atomic(&file, &iv_codecs::encode(&*screen.shown.image(&pixels)?, format, quality, original.as_deref())?)
                })
                .await;
            this.update(cx, |this, cx| {
                this.saving = false;
                match outcome {
                    Ok(()) => this.written(path, &image, cx),
                    Err(e) => this.save_failed(&e, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// `saved` is now the file at `path`.
    fn written(&mut self, path: PathBuf, saved: &Arc<PixelBuffer>, cx: &mut Context<Self>) {
        self.filmstrip.update(cx, |strip, cx| strip.forget(&path, cx));
        let replaced_shown = self.current_file().is_some_and(|shown| same_file(shown, &path));
        // in edit mode the written file takes the original's place on screen
        if self.edit_saved(saved) {
            // the pixels on screen are the saved ones: no way back to the old ones first
            self.drop_edit();
            self.open_path(path, cx);
            return;
        }
        if replaced_shown {
            if self.editing.is_some() {
                // edited further while the file was written
                self.edit_outdated();
            } else {
                self.open_path(path.clone(), cx);
            }
        }
        let mapped = if saved.format() == PixelFormat::Rgba8 { "" } else { " (tone mapped to 8 bits)" };
        self.state.set_notice(format!("Saved {}{mapped}", path.display()));
        cx.notify();
    }

    fn screen_of(&mut self, image: &PixelBuffer) -> Screen {
        // the file's pixels: a resize leaves an 8-bit picture of an HDR file
        let file = self.edit_original();
        let format = file.as_ref().map_or_else(|| image.format(), |o| o.format());
        Screen { hdr_file: format != PixelFormat::Rgba8, shown: self.displayed(image) }
    }

    fn save_failed(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.state.set_notice(format!("Cannot save: {reason}"));
        cx.notify();
    }
}

const RANGE_LOST: &str = "it is an HDR picture, and the range would be lost";

/// What a write needs to know about the picture as it was when the user asked for it.
#[derive(Clone, Copy)]
struct Screen {
    shown: Displayed,
    hdr_file: bool,
}

fn extension_of(format: SaveFormat) -> &'static str {
    match format {
        SaveFormat::Png => "png",
        SaveFormat::Jpeg => "jpg",
        SaveFormat::Bmp => "bmp",
        SaveFormat::WebP => "webp",
    }
}

/// The path and format "Save as" writes for the chosen name. A name without extension gets that
/// of the `chosen` format; the system's "replace?" question never saw that name, so it must be
/// free.
fn named(path: PathBuf, chosen: SaveFormat) -> Result<(PathBuf, SaveFormat), String> {
    let Some(extension) = path.extension() else {
        let path = path.with_extension(extension_of(chosen));
        if path.exists() {
            return Err(format!("\"{}\" already exists", file_name(&path)));
        }
        return Ok((path, chosen));
    };
    match SaveFormat::from_extension(&extension.to_string_lossy()) {
        Some(format) => Ok((path, format)),
        None => Err("use a name ending in .png, .jpg, .bmp or .webp".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_chooses_the_format() {
        let format = |name: &str| named(name.into(), SaveFormat::Png).map(|(p, f)| (p.to_string_lossy().into_owned(), f));
        assert_eq!(format("x/a.JPG"), Ok(("x/a.JPG".to_owned(), SaveFormat::Jpeg)));
        assert_eq!(format("no-such-dir/a"), Ok(("no-such-dir/a.png".to_owned(), SaveFormat::Png)));
        assert!(format("a.gif").is_err());
        assert_eq!(named("no-such-dir/b".into(), SaveFormat::WebP), Ok(("no-such-dir/b.webp".into(), SaveFormat::WebP)));
    }
}
