//! The slideshow: full screen, and the next image of the folder a few seconds after the last one
//! appeared. Anything that works on the shown image stops it. With the projector open the show is
//! there, and the main window stays as it is.

use std::path::Path;
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, AsyncApp, Context, Task, WeakEntity, Window};

use crate::viewer_shell::ViewerShell;

/// How long one image stays.
pub const SLIDE_TIME: Duration = Duration::from_secs(4);

/// A running slideshow.
pub(crate) struct Slideshow {
    /// Counts down to the next image; `None` while that image is loading.
    timer: Option<Task<()>>,
    /// Files in a row that could not be opened.
    failures: usize,
    /// The window to take out of full screen at the end, when the slideshow put it there.
    restore: Option<AnyWindowHandle>,
}

impl ViewerShell {
    pub fn is_slideshow(&self) -> bool {
        self.slideshow.is_some()
    }

    pub fn toggle_slideshow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slideshow.is_some() {
            self.stop_slideshow(cx);
            return;
        }
        if self.folder.as_ref().is_none_or(|f| f.len() < 2) || self.current.is_none() {
            return;
        }
        let restore = (!self.is_projecting() && !window.is_fullscreen()).then(|| window.window_handle());
        if restore.is_some() {
            self.toggle_full_screen(window, cx);
        }
        // work on one image has no place in a show of many
        self.end_edit(cx);
        if self.picking.is_active() {
            self.picking.toggle();
        }
        self.info_open = false;
        self.slideshow = Some(Slideshow { timer: None, failures: 0, restore });
        // a load in flight starts the clock when it arrives
        if self.pending.is_none() {
            self.start_slide_timer(cx);
        }
        cx.notify();
    }

    pub(crate) fn stop_slideshow(&mut self, cx: &mut Context<Self>) {
        let Some(show) = self.slideshow.take() else { return };
        if let Some(handle) = show.restore {
            // later: callers may have no window at hand, or be in the middle of using it
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        if window.is_fullscreen() {
                            crate::viewer_shell::set_sheet_top(false, cx);
                            window.toggle_fullscreen();
                        }
                    })
                    .ok();
            });
        }
        cx.notify();
    }

    /// The image being waited for is on its way: no countdown until it is here.
    pub(crate) fn hold_slide_timer(&mut self) {
        if let Some(show) = &mut self.slideshow {
            show.timer = None;
        }
    }

    pub(crate) fn slide_shown(&mut self, cx: &mut Context<Self>) {
        if let Some(show) = &mut self.slideshow {
            show.failures = 0;
            self.start_slide_timer(cx);
        }
    }

    /// Go past a file that cannot be opened; give up when none of the others can either.
    pub(crate) fn slide_failed(&mut self, path: &Path, cx: &mut Context<Self>) {
        let (Some(show), Some(folder)) = (&mut self.slideshow, &self.folder) else { return };
        show.failures += 1;
        if show.failures >= folder.len() {
            self.stop_slideshow(cx);
            return;
        }
        // the folder still points at the image on screen, so ask what follows the bad one
        match folder.after(path).map(Path::to_path_buf) {
            Some(next) => {
                let folder = folder.clone();
                self.load(next, Some(folder), cx);
            }
            None => self.stop_slideshow(cx),
        }
    }

    fn start_slide_timer(&mut self, cx: &mut Context<Self>) {
        let timer = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(SLIDE_TIME).await;
            this.update(cx, |this, cx| {
                if this.folder.as_ref().is_some_and(|f| f.len() >= 2) {
                    this.open_next(cx);
                } else {
                    this.stop_slideshow(cx);
                }
            })
            .ok();
        });
        if let Some(show) = &mut self.slideshow {
            show.timer = Some(timer);
        }
    }
}
