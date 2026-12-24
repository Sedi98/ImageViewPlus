//! The projector: a second window with the shown picture and nothing else, always fitted, full
//! screen on another monitor when there is one. It follows the main window and closes with it.
//! It has its own surface, as size, scale and monitor profile belong to a window.

use iv_i18n::{t, tf};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, TitleBar};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, DisplayId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, RenderImage, Rgba,
    Styled as _, WeakEntity, Window, WindowBounds, WindowOptions, div, px, size,
};
use iv_core::PixelBuffer;
use iv_render::ToneSettings;

use crate::actions::{CONTEXT, FullScreen, ToggleProjector};
use crate::backdrop::Backdrop;
use crate::canvas_surface::CanvasSurface;
use crate::viewer_canvas::{SharedSurface, viewer_canvas};
use crate::viewer_shell::ViewerShell;

/// The main window's side of the projector.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Projection {
    /// Asked for; the window is not there yet.
    Opening,
    Open(AnyWindowHandle),
}

/// The monitor to project on: the first that the main window is not on.
fn other_display<T: PartialEq + Copy>(all: &[T], main: Option<T>) -> Option<T> {
    let main = main?;
    all.iter().copied().find(|&d| d != main)
}

/// The native name, for the task bar and Alt+Tab; the title bar shows the same.
const TITLE_KEY: &str = "window.projector";

/// Full screen on `target`; without one, an ordinary window to drag or make full screen, so
/// that the main window is never covered.
fn window_options(target: Option<DisplayId>, cx: &App) -> WindowOptions {
    let full = target.and_then(|id| cx.find_display(id)).map(|d| WindowBounds::Fullscreen(d.bounds()));
    WindowOptions {
        window_bounds: Some(full.unwrap_or_else(|| {
            WindowBounds::Windowed(Bounds::centered(None, size(px(800.), px(560.)), cx))
        })),
        display_id: target,
        // the keyboard stays with the main window
        focus: false,
        window_min_size: Some(size(px(320.), px(240.))),
        app_id: Some(crate::APP_ID.to_owned()),
        ..TitleBar::window_options()
    }
}

impl ViewerShell {
    /// Whether the projector window is there or on its way.
    pub fn is_projecting(&self) -> bool {
        self.projection.is_some()
    }

    pub fn toggle_projector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.projection {
            // a second press before the window exists
            Some(Projection::Opening) => {}
            Some(Projection::Open(handle)) => {
                self.projection = None;
                handle.update(cx, |_, window, _| window.remove_window()).ok();
            }
            None => {
                self.projection = Some(Projection::Opening);
                let main = window.display(cx).map(|d| d.id());
                let shell = cx.entity().downgrade();
                // later: the new window reads the shell, which is being updated right now
                cx.defer(move |cx| open(shell, main, cx));
            }
        }
        cx.notify();
    }

    fn projector_closed(&mut self, handle: AnyWindowHandle, cx: &mut Context<Self>) {
        // one that was toggled off reports late, maybe after the next one was asked for
        if self.projection == Some(Projection::Open(handle)) {
            self.projection = None;
            cx.notify();
        }
    }
}

fn open(shell: WeakEntity<ViewerShell>, main: Option<DisplayId>, cx: &mut App) {
    let displays: Vec<DisplayId> = cx.displays().iter().map(|d| d.id()).collect();
    let options = window_options(other_display(&displays, main), cx);
    let source = shell.clone();
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        let projector = cx.new(|cx| Projector::new(source.upgrade(), window, cx));
        let handle = window.window_handle();
        window.set_window_title(t(TITLE_KEY));
        cx.observe_release(&projector, move |_, cx| {
            source.update(cx, |shell, cx| shell.projector_closed(handle, cx)).ok();
        })
        .detach();
        let focus = projector.read(cx).focus.clone();
        focus.focus(window, cx);
        projector
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let opened = opening.await;
        shell
            .update(cx, |shell, cx| {
                match opened {
                    Ok((handle, _)) => shell.projection = Some(Projection::Open(handle)),
                    Err(e) => {
                        shell.projection = None;
                        shell.state.set_error(tf("status.cannot_projector", &[("error", &e)]));
                    }
                }
                cx.notify();
            })
            .ok();
    })
    .detach();
}

/// The content of the projector window.
struct Projector {
    shell: WeakEntity<ViewerShell>,
    surface: Option<SharedSurface>,
    frame_cache: Rc<RefCell<Option<Arc<RenderImage>>>>,
    /// The buffer on the surface.
    shown: Option<Arc<PixelBuffer>>,
    focus: FocusHandle,
    activation: Option<gpui_kit::Subscription>,
}

impl Projector {
    fn new(shell: Option<Entity<ViewerShell>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            shell: shell.as_ref().map_or_else(WeakEntity::new_invalid, Entity::downgrade),
            surface: CanvasSurface::new().ok().map(|s| Rc::new(RefCell::new(s))),
            frame_cache: Rc::default(),
            shown: None,
            focus: cx.focus_handle(),
            activation: None,
        };
        match shell {
            Some(shell) => {
                cx.observe(&shell, |this, shell, cx| this.follow(&shell, cx)).detach();
                // the app quits with its last window, so this one must not outlive the main one
                cx.observe_release_in(&shell, window, |_, _, window, _| window.remove_window()).detach();
                this.follow(&shell, cx);
            }
            // the main window was closed while this one was opening
            None => window.defer(cx, |window, _| window.remove_window()),
        }
        this
    }

    /// Take over what the main window shows now.
    fn follow(&mut self, shell: &Entity<ViewerShell>, cx: &mut Context<Self>) {
        let Some(surface) = &self.surface else { return };
        let shell = shell.read(cx);
        let mut surface = surface.borrow_mut();
        let tone = Some(ToneSettings {
            transfer: shell.hdr.transfer,
            options: shell.tone(),
            content_peak_nits: shell.hdr.peak_nits,
        });
        let same = match (&self.shown, &shell.current) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            let size = |b: &Arc<PixelBuffer>| (b.width(), b.height());
            let placed = match &shell.current {
                // an animation frame: no mip levels, as in the main window
                Some(b) if shell.animation.is_some() && self.shown.as_ref().map(size) == Some(size(b)) => {
                    surface.set_frame(b.clone()).is_ok()
                }
                Some(b) => surface.set_image(b.clone()).is_ok(),
                None => {
                    surface.clear_image();
                    true
                }
            };
            if placed {
                self.shown = shell.current.clone();
            }
        }
        // only on a change: setting it redraws, and the shell notifies for every mouse move
        if surface.tone_mapping() != tone {
            surface.set_tone_mapping(tone);
        }
        if !same && let Some(peak) = shell.peak {
            surface.set_measured_peak(peak);
        }
        drop(surface);
        cx.notify();
    }

    fn backdrop(&self, cx: &App) -> Option<Backdrop> {
        let shell = self.shell.upgrade()?;
        let c: Rgba = cx.theme().background.to_rgb();
        let theme = [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
        Some(Backdrop::from_config(&shell.read(cx).config, theme))
    }
}

impl Render for Projector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active()
                    && let Some(surface) = &this.surface
                {
                    surface.borrow_mut().recheck_screen();
                }
            })
        });
        if let (Some(surface), Some(backdrop)) = (&self.surface, self.backdrop(cx)) {
            surface.borrow_mut().set_backdrop(backdrop);
        }
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ToggleProjector, window, _| window.remove_window()))
            .on_action(cx.listener(|_, _: &FullScreen, window, _| window.toggle_fullscreen()))
            .on_key_down(cx.listener(|_, e: &KeyDownEvent, window, _| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .children((!window.is_fullscreen()).then(|| TitleBar::new().child(t(TITLE_KEY))))
            // no canvas without a picture: an empty surface never gets clean and would repaint forever
            .child(div().flex_1().min_h_0().children(
                self.surface
                    .as_ref()
                    .filter(|_| self.shown.is_some())
                    .map(|s| viewer_canvas(s.clone(), self.frame_cache.clone(), 0.0)),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use iv_core::PixelFormat;

    #[gpui_kit::test]
    fn it_shows_what_the_main_window_shows_until_that_is_deleted(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(cx);
        });
        let dir = std::env::temp_dir().join(format!("iv-projector-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.gif");
        {
            use image::codecs::gif::{GifEncoder, Repeat};
            let mut enc = GifEncoder::new(std::fs::File::create(&file).unwrap());
            enc.set_repeat(Repeat::Infinite).unwrap();
            for v in [0u8, 200] {
                let img = image::RgbaImage::from_pixel(8, 4, image::Rgba([v, v, v, 255]));
                enc.encode_frame(image::Frame::new(img)).unwrap();
            }
        }
        let shell = cx.new(ViewerShell::new);
        let mut content = None;
        let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
            let projector = cx.new(|cx| Projector::new(Some(shell.clone()), window, cx));
            content = Some(projector.clone());
            Root::new(projector, window, cx)
        });
        let projector = content.unwrap();
        let check = |cx: &mut TestAppContext, step: &str| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
            cx.update(|cx| {
                let shown = projector.read(cx).shown.as_ref().map(Arc::as_ptr);
                assert_eq!(shown, shell.read(cx).current.as_ref().map(Arc::as_ptr), "{step}");
                shown
            })
        };
        assert!(check(cx, "empty").is_none());

        cx.executor().allow_parking();
        shell.update(cx, |s, cx| s.open_path(file.clone(), cx));
        let first = check(cx, "opened");
        assert!(first.is_some());
        shell.update(cx, |s, cx| s.step_frame(1, cx));
        assert_ne!(check(cx, "next frame"), first);

        let other = Arc::new(PixelBuffer::new(1, 1, PixelFormat::Rgba8, vec![1, 2, 3, 255]).unwrap());
        shell.update(cx, |s, cx| s.show_image("b.png", other, cx));
        check(cx, "another picture");

        shell.update(cx, |s, cx| s.forget_file(&file, cx));
        assert!(check(cx, "deleted").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn it_projects_on_a_monitor_the_main_window_is_not_on() {
        assert_eq!(other_display(&[1, 2, 3], Some(1)), Some(2));
        assert_eq!(other_display(&[1, 2], Some(2)), Some(1));
        assert_eq!(other_display(&[1], Some(1)), None);
        // unknown where the main window is: do not risk covering it
        assert_eq!(other_display(&[1, 2], None), None);
    }
}
