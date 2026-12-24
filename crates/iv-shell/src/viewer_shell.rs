use iv_i18n::{t, tf};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::component::{ActiveTheme, TitleBar, WindowExt as _, Theme};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::base::ValueMapping;
use gpui_kit::{
    App, AppContext as _, AsyncApp, AsyncWindowContext, Bounds, ClipboardItem, Context, DispatchPhase, Entity, ExternalPaths, FocusHandle, KeyDownEvent,
    InteractiveElement as _, IntoElement, StatefulInteractiveElement as _, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, PathPromptOptions, Render, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Styled as _, Subscription, Task, TestSupportExt as _, WeakEntity, Window, WindowBounds, canvas, div, px, size,
};
use iv_config::{Config, ConfigStore};
use iv_keys::Resolved;
use iv_tools::transform::Transform;
use iv_core::{HdrInfo, PixelFormat, Animation, Decoders, FileTrash, PixelBuffer, PrintBackend as _};
use iv_tools::frames::Player;
use iv_print::PrintSettings;
use iv_trash::RecycleBin;
use iv_hdr::{Levels, ToneOptions, TransferFunction};
use iv_render::ToneSettings;
use iv_view::{MAX_ZOOM, MIN_ZOOM, Point};

use crate::actions::{
    ActualSize, CONTEXT, FitToWindow, NextImage, OpenFile, OverwriteImage, SaveImage, PanDown, PanLeft, PanRight, PanUp,
    OpenSettings, PreviousImage, ToggleColorPicker, ToggleCrop, ResizeImage, PrintImage, RunExternalTool, RotateLeft, RotateRight, PlayPause, PreviousFrame, NextFrame, DeleteImage, CopyImage, ShowInExplorer, ImageInfo, FullScreen, ZoomIn, ZoomOut, apply_hotkeys,
};
use crate::{
    Backdrop, CanvasSurface, ColorPicking, Cropping, PrintPanel, ResizePanel, SettingsPanel, Controls, FolderList, Loaded, SharedSurface, ShellState, FileInfo, WHEEL_NOTCH, load,
    viewer_canvas,
};
use crate::printing::{build_pdf, pdf_file_name};
use crate::appearance::set_theme_choice;
use crate::bottom_bar::BottomBar;
use crate::straightening::Straightening;
use crate::edit_panel::EditTab;
use crate::enhancing::Enhancing;
use crate::stylizing::Stylizing;
use crate::brush::Brush;
use crate::marking::Marking;
use crate::repairing::Repairing;
use gpui_kit::prelude::FluentBuilder as _;
use crate::filmstrip::Filmstrip;
use crate::slideshow::Slideshow;
use crate::actions::{ToggleFilmstrip, ToggleProjector, ToggleSlideshow};
use crate::projector::Projection;
use crate::info_panel::InfoPanel;
use crate::toolbar::Toolbar;
use crate::actions::{Redo, Undo};
use crate::edit_bar::EditBar;
use crate::editing::{EditSession, EditStatus};

/// Key of the print settings in `Config::tools`.
const PRINT_TOOL_ID: &str = "print";

/// Root view of the main window.
pub struct ViewerShell {
    pub(crate) state: ShellState,
    controls: Controls,
    focus: FocusHandle,
    /// `None` when no GPU adapter could be opened; the window then stays on the empty view.
    pub(crate) surface: Option<SharedSurface>,
    decoders: Arc<Decoders>,
    pub(crate) folder: Option<FolderList>,
    /// The file of the load in flight.
    pub(crate) pending: Option<PathBuf>,
    pub(crate) trash: Arc<dyn FileTrash>,
    /// Bumped by every load request; a result for an older request is dropped.
    /// Number of the newest open request; shared with workers so a superseded one stops early.
    load_seq: Arc<AtomicU64>,
    /// Of the shown image (or of the one it was cropped from).
    pub(crate) hdr: HdrInfo,
    frame_cache: Rc<RefCell<Option<Arc<RenderImage>>>>,
    pub(crate) config: Config,
    store: Option<ConfigStore>,
    /// Outcome of the last hotkey binding: conflicts and ignored entries for the settings UI.
    hotkeys: Resolved,
    /// The shown image, kept for the tools (picking reads pixels from it).
    pub(crate) current: Option<Arc<PixelBuffer>>,
    pub(crate) picking: ColorPicking,
    pub(crate) cropping: Cropping,
    /// Set while the shown image is an animation.
    pub(crate) animation: Option<Playback>,
    /// Advances `animation`; dropping it stops the clock.
    ticker: Option<Task<()>>,
    /// Registered at the first render, which is the first time there is a window.
    activation: Option<Subscription>,
    /// What the window was last told to call itself.
    window_title: String,
    zoom_slider: Entity<SliderState>,
    pub(crate) straighten_slider: Entity<SliderState>,
    pub(crate) straightening: Straightening,
    pub(crate) enhancing: Enhancing,
    pub(crate) stylizing: Stylizing,
    pub(crate) repairing: Repairing,
    pub(crate) marking: Marking,
    pub(crate) brush: Brush,
    /// The open tab of edit mode.
    pub(crate) edit_tab: EditTab,
    /// The factor the slider was last moved to; it is moved only when the zoom leaves it.
    slider_factor: Option<f64>,
    pub(crate) info_open: bool,
    pub(crate) filmstrip: Entity<Filmstrip>,
    filmstrip_open: bool,
    pub(crate) slideshow: Option<Slideshow>,
    /// The projector window, while there is one.
    pub(crate) projection: Option<Projection>,
    /// Set in edit mode.
    pub(crate) editing: Option<EditSession>,
    /// Measured peak of the shown HDR file, for the way back to its original pixels.
    pub(crate) peak: Option<Levels>,
    /// Of the shown picture, in EV; see `hdr_panel`.
    pub(crate) exposure: f64,
    pub(crate) exposure_slider: Entity<SliderState>,
    pub(crate) slider_exposure: f64,
    close_guarded: bool,
    /// A save is being checked or written.
    pub(crate) saving: bool,
    /// What "Save as" offered last.
    pub(crate) save_choice: crate::save_panel::SaveChoice,
}

pub(crate) struct Playback {
    animation: Animation,
    player: Player,
}

impl ViewerShell {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // the viewport's own range; logarithmic, so 100% sits in the middle
        let zoom_slider = cx.new(|_| {
            SliderState::new().min(MIN_ZOOM as f32).max(MAX_ZOOM as f32).step(0.0001).mapping(ValueMapping::Logarithmic)
        });
        cx.subscribe(&zoom_slider, |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                this.zoom_to(f64::from(value.end()), cx);
            }
        })
        .detach();
        let straighten_slider = cx.new(|_| SliderState::new().min(-45.0).max(45.0).step(1.0).default_value(0.0));
        cx.subscribe(&straighten_slider, |this, _, event: &SliderEvent, cx| match event {
            SliderEvent::Change(value) => this.preview_straighten(value.end(), cx),
            SliderEvent::Release(_) => this.apply_straighten(cx),
        })
        .detach();
        let exposure_slider = cx.new(|_| crate::hdr_panel::exposure_slider());
        cx.subscribe(&exposure_slider, |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                this.set_exposure(f64::from(value.end()), cx);
            }
        })
        .detach();
        let decoders = Arc::new(iv_codecs::default_decoders().expect("built-in decoders have unique names"));
        let shell = cx.entity().downgrade();
        let filmstrip = cx.new(|_| Filmstrip::new(shell, decoders.clone()));
        Self {
            filmstrip,
            filmstrip_open: false,
            slideshow: None,
            projection: None,
            editing: None,
            peak: None,
            exposure: 0.0,
            exposure_slider,
            slider_exposure: 0.0,
            close_guarded: false,
            saving: false,
            save_choice: Default::default(),
            zoom_slider,
            straighten_slider,
            straightening: Straightening::default(),
            enhancing: Enhancing::new(cx),
            stylizing: Stylizing::default(),
            repairing: Repairing::new(cx),
            marking: Marking::new(cx),
            brush: Brush::default(),
            edit_tab: EditTab::Crop,
            slider_factor: None,
            info_open: false,
            state: ShellState::new(),
            controls: Controls::new(),
            focus: cx.focus_handle(),
            surface: CanvasSurface::new().ok().map(|s| Rc::new(RefCell::new(s))),
            decoders,
            folder: None,
            pending: None,
            trash: Arc::new(RecycleBin),
            load_seq: Arc::new(AtomicU64::new(0)),
            hdr: HdrInfo::default(),
            frame_cache: Rc::default(),
            config: Config::default(),
            store: None,
            hotkeys: iv_keys::resolve(&Default::default()),
            current: None,
            picking: ColorPicking::default(),
            cropping: Cropping::default(),
            animation: None,
            ticker: None,
            activation: None,
            window_title: String::new(),
        }
    }

    /// Focus the view to give it the keyboard (`handle.focus(window, cx)`), so the shortcuts work.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The picture in use: the file's, or the step of the edit (tests).
    pub fn picture(&self) -> Option<&Arc<PixelBuffer>> {
        self.current.as_ref()
    }

    /// Show `buffer` fitted to the window.
    pub fn show_image(
        &mut self,
        file_name: &str,
        buffer: Arc<PixelBuffer>,
        cx: &mut Context<Self>,
    ) {
        self.place_image(file_name, buffer, false, cx);
    }

    /// `edited` keeps zoom and pan when the size stays.
    pub(crate) fn place_image(&mut self, file_name: &str, buffer: Arc<PixelBuffer>, edited: bool, cx: &mut Context<Self>) {
        let Some(surface) = &self.surface else { return };
        let (w, h) = (buffer.width(), buffer.height());
        let placed = {
            let mut surface = surface.borrow_mut();
            if edited { surface.replace_image(buffer.clone()) } else { surface.set_image(buffer.clone()) }
        };
        if placed.is_ok() {
            // whatever replaces the image (a file, a crop, a resize) is still
            self.animation = None;
            self.ticker = None;
            self.current = Some(buffer);
            self.straightening.settle();
            self.enhancing.tool.settle();
            self.stylizing.tool.settle();
            self.repairing.forget();
            self.brush.forget();
            self.picking.clear();
            self.cropping.reset_for((w, h));
            self.state.set_image(file_name, w, h);
            self.apply_tone();
            cx.notify();
        }
    }

    /// Play `animation`, whose first frame `show_image` has just put on screen.
    fn start_animation(&mut self, animation: Animation, cx: &mut Context<Self>) {
        let player = Player::new(animation.frames.iter().map(|f| f.delay_ms), animation.plays);
        self.animation = Some(Playback { animation, player });
        // also redraws frame 0 without mips, so it does not look different from the others
        self.show_frame(cx);
        self.run_ticker(cx);
    }

    /// Put the player's frame on screen. Zoom, pan and the tools stay as they are.
    pub(crate) fn show_frame(&mut self, cx: &mut Context<Self>) {
        let (Some(playback), Some(surface)) = (&self.animation, &self.surface) else { return };
        let index = playback.player.frame();
        let buffer = playback.animation.frames[index].buffer.clone();
        if surface.borrow_mut().set_frame(buffer.clone()).is_ok() {
            self.current = Some(buffer.clone());
            self.state.set_frame(Some((index + 1, playback.player.frame_count())));
            let shown = self.displayed(&buffer);
            self.picking.refresh(&buffer, &shown);
            cx.notify();
        }
    }

    /// (Re)start the clock if the animation is playing, else stop it.
    fn run_ticker(&mut self, cx: &mut Context<Self>) {
        self.ticker = None;
        if !self.animation.as_ref().is_some_and(|a| a.player.is_playing()) {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let executor = cx.background_executor().clone();
            let mut last = executor.now();
            loop {
                let Ok(Some(wait)) = this.read_with(cx, |this, _| {
                    this.animation.as_ref().and_then(|a| a.player.time_to_next())
                }) else {
                    return;
                };
                executor.timer(Duration::from_millis(wait)).await;
                // measured, so late timers do not slow the animation down
                let now = executor.now();
                let elapsed = now.duration_since(last).as_millis() as u64;
                last += Duration::from_millis(elapsed);
                let updated = this.update(cx, |this, cx| {
                    if this.animation.as_mut().is_some_and(|a| a.player.advance(elapsed)) {
                        this.show_frame(cx);
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        }));
    }

    pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
        // the edit works on the frame that was on screen
        if self.editing.is_some() {
            return;
        }
        let Some(playback) = &mut self.animation else { return };
        playback.player.toggle();
        self.show_frame(cx); // playing a finished animation jumps back to the start
        self.run_ticker(cx);
    }

    /// A tool works on the frame the user sees, so it stops the animation.
    /// Returns whether it was playing.
    pub(crate) fn pause(&mut self) -> bool {
        if let Some(playback) = &mut self.animation
            && playback.player.is_playing()
        {
            playback.player.toggle();
            self.ticker = None;
            return true;
        }
        false
    }

    /// Show the previous (`-1`) or next (`1`) frame and pause.
    pub fn step_frame(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        let Some(playback) = &mut self.animation else { return };
        playback.player.step(by);
        self.ticker = None;
        self.show_frame(cx);
    }

    /// Open `path`: decode on a worker thread, scan its folder, then show it. The current image
    /// stays until the new one is ready, and stays for good if the file cannot be opened.
    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.load(path, None, cx);
    }

    pub fn open_next(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = &self.folder {
            let (path, folder) = (f.peek_next().to_path_buf(), f.clone());
            self.step_to(path, folder, cx);
        }
    }

    pub fn open_previous(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = &self.folder {
            let (path, folder) = (f.peek_prev().to_path_buf(), f.clone());
            self.step_to(path, folder, cx);
        }
    }

    /// A second press while a big file is still on its way would decode it twice at once, and
    /// hold both in memory.
    fn step_to(&mut self, path: PathBuf, folder: FolderList, cx: &mut Context<Self>) {
        if self.pending.as_deref() != Some(path.as_path()) {
            self.load(path, Some(folder), cx);
        }
    }

    /// Open a file of the current folder, picked in the filmstrip.
    pub(crate) fn open_listed(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // the keys keep working on the image
        self.focus.focus(window, cx);
        let folder = self.folder.clone();
        self.load(path, folder, cx);
    }

    pub fn toggle_filmstrip(&mut self, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        self.filmstrip_open = !self.filmstrip_open && self.current.is_some();
        cx.notify();
    }

    pub fn filmstrip(&self) -> &Entity<Filmstrip> {
        &self.filmstrip
    }

    pub(crate) fn load(&mut self, path: PathBuf, folder: Option<FolderList>, cx: &mut Context<Self>) {
        self.hold_slide_timer();
        let seq = self.load_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let latest = self.load_seq.clone();
        self.state.set_loading();
        self.pending = Some(path.clone());
        cx.notify();
        let decoders = self.decoders.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(
                    async move {
                        let superseded = || latest.load(Ordering::SeqCst) != seq;
                        load(&decoders, &path, folder, &superseded).map_err(|e| (path, e))
                    },
                )
                .await;
            this.update(cx, |this, cx| this.finish_load(seq, result, cx))
                .ok();
        })
        .detach();
    }

    fn finish_load(
        &mut self,
        seq: u64,
        result: Result<Loaded, (PathBuf, String)>,
        cx: &mut Context<Self>,
    ) {
        if seq != self.load_seq.load(Ordering::SeqCst) {
            return; // a newer request owns the state
        }
        self.pending = None;
        match result {
            Ok(Loaded {
                path,
                folder,
                buffer,
                animation,
                hdr,
                peak,
                bytes,
                pyramid,
            }) => {
                // exposure belongs to one picture: another file starts neutral
                if self.current_file() != Some(path.as_path()) {
                    self.exposure = 0.0;
                }
                let mut folder = folder;
                folder.set_descending(self.config.sort_descending);
                // after the order is applied: the number is the place in that order
                self.state.set_position(Some(folder.position()));
                self.folder = Some(folder);
                // crop and resize results keep it until the next file
                self.hdr = hdr;
                self.peak = peak;
                self.drop_edit();
                if let (Some(pyramid), Some(surface)) = (pyramid, &self.surface) {
                    surface.borrow_mut().offer_pyramid(pyramid);
                }
                self.show_image(&file_name(&path), buffer, cx);
                self.state.set_file(FileInfo::new(&path, bytes));
                if let (Some(peak), Some(surface)) = (peak, &self.surface) {
                    surface.borrow_mut().set_measured_peak(peak);
                }
                if let Some(animation) = animation {
                    self.start_animation(animation, cx);
                }
                self.slide_shown(cx);
            }
            Err((path, message)) => {
                self.state
                    .set_error(format!("{}: {message}", file_name(&path)));
                cx.notify();
                self.slide_failed(&path, cx);
            }
        }
    }

    /// Where deleted files go (tests use a fake).
    pub fn set_trash(&mut self, trash: Arc<dyn FileTrash>) {
        self.trash = trash;
    }

    /// The file on screen; `None` for an empty window or an image that was never a file.
    pub fn current_file(&self) -> Option<&Path> {
        self.current.as_ref()?;
        self.folder.as_ref().map(FolderList::current)
    }

    /// `path` is gone from the disk: take it out of the folder and off the screen.
    pub(crate) fn forget_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let was_shown = self.current_file() == Some(path);
        let remains = self.folder.as_mut().is_none_or(|f| f.remove(path));
        if !remains {
            self.folder = None;
        }
        if was_shown {
            self.close_image();
        }
        let in_flight = self.pending.clone();
        if let Some(folder) = self.folder.clone() {
            self.state.set_position(Some(folder.position()));
            match in_flight {
                // the load in flight holds the old list; ask again with the new one
                Some(next) if next != path => self.load(next, Some(folder), cx),
                Some(_) => self.load(folder.current().to_path_buf(), Some(folder), cx),
                None if was_shown => self.load(folder.current().to_path_buf(), Some(folder), cx),
                None => {}
            }
        } else if !remains && in_flight.is_none_or(|p| p == path) {
            // the only file is gone and nothing else is on the way
            self.load_seq.fetch_add(1, Ordering::SeqCst);
            self.pending = None;
            self.state.clear();
        }
        cx.notify();
    }

    /// Back to the empty window.
    fn close_image(&mut self) {
        if let Some(surface) = &self.surface {
            surface.borrow_mut().clear_image();
        }
        self.animation = None;
        self.ticker = None;
        self.current = None;
        self.picking.clear();
        self.drop_edit();
        self.cropping.close();
        self.hdr = HdrInfo::default();
        self.exposure = 0.0;
        self.state.clear();
    }

    fn prompt_open(&mut self, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                this.update(cx, |this, cx| this.open_path(path, cx)).ok();
            }
        })
        .detach();
    }

    /// Current zoom factor (1.0 = 100%), `None` while no image is shown.
    pub fn zoom_factor(&self) -> Option<f64> {
        let surface = self.surface.as_ref()?.borrow();
        surface.has_image().then(|| surface.viewport().factor())
    }

    /// Whether the next paint will render the image again.
    pub fn needs_redraw(&self) -> bool {
        self.surface.as_ref().is_some_and(|s| s.borrow().is_dirty())
    }

    /// Top-left of the visible source region in image pixels; `(0, 0)` without an image.
    pub fn pan_offset(&self) -> (f64, f64) {
        self.surface.as_ref().map_or((0.0, 0.0), |s| {
            let r = s.borrow().viewport().source();
            (r.x, r.y)
        })
    }

    /// Tone mapping for float images; redraws at once, the photo is not reloaded.
    pub fn set_tone_options(&mut self, options: ToneOptions, cx: &mut Context<Self>) {
        self.exposure = options.exposure;
        self.config.tone_map = ToneOptions { exposure: 0.0, ..options };
        self.apply_tone();
        cx.notify();
    }

    /// How the shown image is read: transfer and declared peak in nits.
    pub fn tone_source(&self) -> Option<(TransferFunction, f64)> {
        let settings = self.surface.as_ref()?.borrow().tone_mapping()?;
        Some((settings.transfer, settings.content_peak_nits))
    }

    /// The settings with the shown picture's own exposure.
    pub(crate) fn tone(&self) -> ToneOptions {
        ToneOptions { exposure: self.exposure, ..self.config.tone_map }
    }

    /// The user's options with what the shown file says about itself; 8-bit images ignore both.
    pub(crate) fn apply_tone(&mut self) {
        if let Some(surface) = &self.surface {
            let settings = ToneSettings {
                transfer: self.hdr.transfer,
                options: self.tone(),
                content_peak_nits: self.hdr.peak_nits,
            };
            surface.borrow_mut().set_tone_mapping(Some(settings));
        }
        // a resting cursor shows the colour as it now looks
        if self.picking.hover().is_some()
            && let Some(buffer) = self.current.clone()
        {
            let shown = self.displayed(&buffer);
            self.picking.refresh(&buffer, &shown);
        }
    }

    /// Apply every setting at once; nothing needs a restart or a reload of the photo.
    pub fn apply_config(&mut self, config: &Config, cx: &mut Context<Self>) {
        self.config = config.clone();
        // the exposure is the picture's, not a setting
        self.config.tone_map.exposure = 0.0;
        self.apply_tone();
        self.controls.set_zoom_speed(config.zoom_speed);
        if let Some(folder) = &mut self.folder {
            folder.set_descending(config.sort_descending);
            self.state.set_position(Some(folder.position()));
        }
        self.hotkeys = apply_hotkeys(&config.hotkeys, cx);
        set_theme_choice(config.theme, cx);
        cx.notify();
    }

    /// Where `save_config` writes. Without a store nothing is saved.
    pub fn set_store(&mut self, store: ConfigStore) {
        self.store = Some(store);
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn hotkeys(&self) -> &Resolved {
        &self.hotkeys
    }

    /// Write the current config; a failure is shown in the status bar, never raised.
    pub fn save_config(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(store) = &mut self.store else { return false };
        let ok = store.save(&self.config);
        if !ok {
            let why = store.last_error().unwrap_or(t("common.unknown_error")).to_owned();
            self.state.set_error(tf("status.cannot_save_settings", &[("error", &why)]));
            cx.notify();
        }
        ok
    }

    /// Change the config through `f` and apply it, without saving (for drags in the settings sheet).
    pub fn preview_config(&mut self, f: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        let mut config = self.config.clone();
        f(&mut config);
        self.apply_config(&config, cx);
    }

    /// Open the settings sheet over the window.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        let shell = cx.entity().downgrade();
        let config = self.config.clone();
        let panel = cx.new(|cx| SettingsPanel::new(shell, config, window, cx));
        window.open_sheet(cx, move |sheet, _, _| sheet.title(t("action.openSettings")).child(panel.clone()));
    }

    /// Change the config through `f`, apply it and save it.
    pub fn update_config(&mut self, f: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        let mut config = self.config.clone();
        f(&mut config);
        self.apply_config(&config, cx);
        self.save_config(cx);
    }

    pub fn state(&self) -> &ShellState {
        &self.state
    }

    /// Window options: the title bar draws itself; 1100 x 750 centred on the primary display
    /// (without explicit bounds the window opened larger than the work area on Windows).
    pub fn window_options(cx: &App) -> gpui_kit::WindowOptions {
        gpui_kit::WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1100.), px(750.)),
                cx,
            ))),
            window_min_size: Some(size(px(400.), px(300.))),
            app_id: Some(crate::APP_ID.to_owned()),
            ..TitleBar::window_options()
        }
    }

    /// Run a viewport command and redraw when it changed something.
    fn with_viewport(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&Controls, &mut iv_view::Viewport) -> bool,
    ) {
        let Some(surface) = &self.surface else { return };
        let mut surface = surface.borrow_mut();
        if !surface.has_image() {
            return;
        }
        if f(&self.controls, surface.viewport_mut()) {
            cx.notify();
        }
    }

    fn local(&self, position: gpui_kit::Point<gpui_kit::Pixels>) -> Point {
        let (x, y) = (f64::from(position.x), f64::from(position.y));
        match &self.surface {
            Some(s) => s.borrow().to_local(x, y),
            None => Point::new(x, y),
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = match event.delta {
            ScrollDelta::Lines(p) => f64::from(p.y) * WHEEL_NOTCH,
            ScrollDelta::Pages(p) => f64::from(p.y) * WHEEL_NOTCH * 3.0,
            // a precise device sends pixels; about 40 px make one notch
            ScrollDelta::Pixels(p) => f64::from(f32::from(p.y)) * WHEEL_NOTCH / 40.0,
        };
        let at = self.local(event.position);
        self.with_viewport(cx, |c, vp| c.wheel(vp, delta, at));
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let at = self.local(event.position);
        if self.is_brushing() {
            // a quick second press paints too
            self.begin_stroke(at, cx);
            return;
        }
        if self.cropping.is_active() {
            if event.click_count == 1 {
                self.begin_crop_drag(at, cx);
            }
            return;
        }
        if self.picking.is_active() && event.click_count == 1 {
            self.update_hover(event.position, cx);
            self.copy_picked(cx);
        }
        if event.click_count >= 2 {
            self.controls.end_drag();
            self.with_viewport(cx, |c, vp| c.toggle_fit_actual(vp, at));
        } else {
            self.controls.begin_drag(at);
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !event.dragging() {
            self.end_drag(cx);
            if self.is_brushing() {
                let at = self.local(event.position);
                self.point_brush(Some(at), cx);
            }
            self.update_hover(event.position, cx);
        }
    }

    /// Pan or edit the crop selection. Fed by window-wide mouse events, so a drag that leaves
    /// the canvas (or the window) still reaches the image edge.
    fn on_drag(&mut self, position: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut Context<Self>) {
        // every drag in the window arrives here (sliders too); only ours may touch the viewport,
        // because mutable access marks the image for a new GPU render
        if !self.cropping.is_dragging() && !self.controls.is_dragging() && !self.brush.is_drawing() {
            return;
        }
        let at = self.local(position);
        if self.brush.is_drawing() {
            self.extend_stroke(at, cx);
            return;
        }
        if self.cropping.is_dragging() {
            self.drag_crop(at, cx);
            return;
        }
        let Some(surface) = self.surface.clone() else {
            return;
        };
        let mut surface = surface.borrow_mut();
        if surface.has_image() && self.controls.drag_to(surface.viewport_mut(), at) {
            cx.notify();
        }
    }

    /// Colour picker: read the pixel under `position` (window coordinates).
    fn update_hover(&mut self, position: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut Context<Self>) {
        if !self.picking.is_active() {
            return;
        }
        let (Some(surface), Some(buffer)) = (&self.surface, self.current.clone()) else { return };
        let at = surface.borrow().to_local(f64::from(position.x), f64::from(position.y));
        let image_point = surface.borrow().viewport().image_point(at);
        let shown = self.displayed(&buffer);
        if self.picking.hover_at(&buffer, &shown, image_point) {
            cx.notify();
        }
    }

    /// Put the HEX code of the picked colour on the clipboard.
    fn copy_picked(&mut self, cx: &mut Context<Self>) {
        let Some(hex) = self.picking.hover().map(|h| h.codes.hex.clone()) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(hex.clone()));
        self.state.set_notice(tf("status.copied", &[("text", &hex)]));
        cx.notify();
    }

    /// The picker and the crop tool share the clicks on the image, so only one is open at a time.
    pub fn toggle_color_picker(&mut self, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        self.picking.toggle();
        if self.picking.is_active() {
            self.info_open = false;
            self.end_edit(cx);
        }
        cx.notify();
    }

    /// Command line of external tool `id` for the file on screen: program and arguments.
    pub fn external_command(&self, id: &str) -> Result<(String, Vec<String>), String> {
        let tool = self
            .config
            .external_tools
            .iter()
            .find(|t| t.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| tf("status.no_external_tool_named", &[("id", &id)]))?;
        let file = self.folder.as_ref().map(|f| f.current().to_string_lossy().into_owned()).ok_or_else(|| t("status.no_file_open"))?;
        Ok((tool.executable.clone(), iv_tools::external::arguments(&tool.arguments, &file)))
    }

    /// Start external tool `id` on the current file, detached. A failure shows in the status bar.
    pub fn run_external_tool(&mut self, id: &str, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        let note = match self.external_command(id) {
            Ok((exe, args)) => match iv_tools::external::start(&exe, &args) {
                Ok(()) => tf("status.started", &[("name", &exe)]),
                Err(e) => tf("status.cannot_start", &[("name", &exe), ("error", &e)]),
            },
            Err(e) => tf("status.cannot_run_tool", &[("error", &e)]),
        };
        self.state.set_notice(note);
        cx.notify();
    }

    /// Open the resize sheet for the shown image.
    pub fn open_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(size) = self.state.size() else { return };
        self.stop_slideshow(cx);
        self.pause();
        let shell = cx.entity().downgrade();
        let panel = cx.new(|cx| ResizePanel::new(shell, size, window, cx));
        window.open_sheet(cx, move |sheet, _, _| sheet.title(t("action.resizeImage")).child(panel.clone()));
    }

    /// Resample the shown image to `w` x `h` on a worker thread and show the result. Like crop,
    /// the file on disk is not touched.
    pub fn apply_resize(&mut self, w: u32, h: u32, filter: iv_tools::resize::Resample, cx: &mut Context<Self>) {
        if self.refuse_while_previewing(cx) {
            return;
        }
        let Some(buffer) = self.current.clone() else { return };
        let source = buffer.clone();
        let shown = self.displayed(&buffer);
        self.state.set_notice(t("status.resizing"));
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx
                .background_spawn(async move {
                    let flat = shown.image(&buffer)?;
                    iv_tools::resize::resize(&flat, w, h, filter).map_err(|e| e.to_string())
                })
                .await;
            this.update(cx, |this, cx| match result {
                // the image it was made from may be gone by now
                Ok(out) if this.current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &source)) => {
                    this.commit_edit(Arc::new(out), cx);
                }
                Ok(_) => {}
                Err(e) => {
                    this.state.set_notice(tf("status.cannot_resize", &[("error", &e)]));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Open the print sheet for the shown image.
    pub fn open_print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_slideshow(cx);
        self.pause();
        if self.refuse_while_previewing(cx) {
            return;
        }
        let Some(image) = self.current.clone() else { return };
        if image.format() == PixelFormat::Rgba8 {
            self.show_print_sheet(image, window, cx);
            return;
        }
        let shown = self.displayed(&image);
        self.state.set_notice(t("status.preparing_print"));
        cx.notify();
        cx.spawn_in(window, async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
            let source = image.clone();
            let flat = cx.background_spawn(async move { shown.image(&source) }).await;
            this.update_in(cx, |this, window, cx| {
                // the picture may be gone by now, or the sheet asked for twice
                let stale = !this.current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &image));
                if stale || window.has_active_sheet(cx) || window.has_active_dialog(cx) {
                    return;
                }
                this.state.clear_notice();
                match flat {
                    Ok(flat) => this.show_print_sheet(flat, window, cx),
                    Err(e) => this.state.set_notice(tf("status.cannot_print", &[("error", &e)])),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_print_sheet(&mut self, image: Arc<PixelBuffer>, window: &mut Window, cx: &mut Context<Self>) {
        let shell = cx.entity().downgrade();
        let settings = self.config.tools.get(PRINT_TOOL_ID).map(PrintSettings::from_json).unwrap_or_default();
        let name = self.state.file_name().unwrap_or_default().to_owned();
        let panel = cx.new(|cx| PrintPanel::new(shell, settings, image, name, window, cx));
        window.open_sheet(cx, move |sheet, _, _| sheet.title(t("common.print")).child(panel.clone()));
    }

    /// Print the shown image with `settings`: remember them, then build the PDF on a worker thread
    /// and either save it (no printer) or hand it to the printer.
    pub fn run_print(&mut self, settings: PrintSettings, cx: &mut Context<Self>) {
        let Some(image) = self.current.clone() else { return };
        let shown = self.displayed(&image);
        let caption = self.state.file_name().unwrap_or_default().to_owned();
        let name = self.state.file_name().unwrap_or(t("common.image")).to_owned();
        self.update_config(|c| { c.tools.insert(PRINT_TOOL_ID.to_owned(), settings.to_json()); }, cx);
        let dir = self.folder.as_ref().and_then(|f| f.current().parent().map(Path::to_path_buf)).unwrap_or_else(std::env::temp_dir);
        let pdf_name = pdf_file_name(&name);
        let destination = settings.printer.is_none().then(|| cx.prompt_for_new_path(&dir, Some(&pdf_name)));
        self.state.set_notice(t("status.preparing_print"));
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let target = match destination {
                Some(rx) => match rx.await {
                    Ok(Ok(Some(path))) => Some(path),
                    Ok(Ok(None)) => {
                        this.update(cx, |this, cx| { this.state.set_notice(t("status.print_cancelled")); cx.notify(); }).ok();
                        return;
                    }
                    _ => {
                        this.update(cx, |this, cx| { this.state.set_notice(t("status.cannot_ask_pdf")); cx.notify(); }).ok();
                        return;
                    }
                },
                None => None,
            };
            let printer = settings.printer.clone();
            let outcome = cx
                .background_spawn(async move {
                    let pdf = build_pdf(&settings, &*shown.image(&image)?, &caption).map_err(|e| e.to_string())?;
                    match (target, printer) {
                        (Some(path), _) => std::fs::write(&path, pdf).map(|()| tf("status.saved", &[("path", &path.display())])).map_err(|e| tf("status.cannot_save_pdf", &[("error", &e)])),
                        (None, Some(printer)) => {
                            let folder = crate::printing::print_folder().map_err(|e| tf("status.cannot_make_print_folder", &[("error", &e)]))?;
                            let file = folder.join(pdf_file_name(&name));
                            crate::printing::purge_old_pdfs(&folder, crate::printing::PRINT_FILE_TTL);
                            std::fs::write(&file, pdf).map_err(|e| tf("status.cannot_write_print_file", &[("error", &e)]))?;
                            crate::printing::SystemPrinter::default().print_pdf(&printer, &file).map(|()| tf("status.sent_to", &[("printer", &printer)])).map_err(|e| e.to_string())
                        }
                        (None, None) => Err(t("status.no_pdf_place").to_owned()),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.state.set_notice(match outcome {
                    Ok(done) => done,
                    Err(e) => tf("status.cannot_print", &[("error", &e)]),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Show `factor` (1.0 = 100%) around the centre of the canvas.
    pub fn zoom_to(&mut self, factor: f64, cx: &mut Context<Self>) {
        self.with_viewport(cx, |c, vp| c.zoom_to(vp, factor));
    }

    /// The info panel takes the place of the other side panels.
    pub fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.info_open = !self.info_open;
        if self.info_open {
            self.end_edit(cx);
            if self.picking.is_active() {
                self.picking.toggle();
            }
        }
        cx.notify();
    }

    pub fn is_info_open(&self) -> bool {
        self.info_open
    }

    /// Full screen drops the title bar; the bottom bar stays, with the way back in it.
    pub(crate) fn toggle_full_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entering = !window.is_fullscreen();
        if !entering {
            // leaving full screen by hand ends the show; the window is restored right here
            self.slideshow = None;
        }
        set_sheet_top(entering, cx);
        window.toggle_fullscreen();
        cx.notify();
    }

    /// Move the slider when the zoom changed by other means.
    fn sync_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let factor = self.zoom_factor();
        if factor != self.slider_factor {
            self.slider_factor = factor;
            if let Some(factor) = factor {
                self.zoom_slider.update(cx, |s, cx| s.set_value(factor as f32, window, cx));
            }
        }
    }

    /// Button text with the action's hotkey.
    fn tip(&self, label: &str, action: &str) -> SharedString {
        match self.hotkeys.for_action(action).first() {
            Some(key) => format!("{label} ({key})").into(),
            None => label.to_owned().into(),
        }
    }

    fn bottom_bar(&self, window: &Window, cx: &Context<Self>) -> BottomBar {
        let full_screen = window.is_fullscreen();
        BottomBar {
            filmstrip_open: self.filmstrip_open,
            slideshow: self.is_slideshow(),
            has_others: self.folder.as_ref().is_some_and(|f| f.len() > 1),
            shell: cx.entity().downgrade(),
            focus: self.focus.clone(),
            parts: self.state.parts(),
            zoom: self.zoom_factor(),
            hdr: self.hdr_button(cx),
            slider: self.zoom_slider.clone(),
            info_open: self.info_open,
            editing: self.editing.is_some(),
            full_screen,
            tips: [
                self.tip(t(if self.filmstrip_open { "bar.hide_filmstrip" } else { "bar.show_filmstrip" }), "filmstrip"),
                self.tip(t(if self.is_slideshow() { "bar.stop_slideshow" } else { "bar.slideshow" }), "slideshow"),
                self.tip(t("info.title"), "imageInfo"),
                self.tip(t("action.fitToWindow"), "fitToWindow"),
                self.tip(t("action.zoomOut"), "zoomOut"),
                self.tip(t("action.zoomIn"), "zoomIn"),
                self.tip(t(if full_screen { "bar.exit_full_screen" } else { "action.fullScreen" }), "fullScreen"),
            ],
        }
    }

    fn info_panel(&self) -> InfoPanel {
        InfoPanel {
            name: self.state.file_name().map(str::to_owned),
            // a crop or a resize is not in the folder of the file it came from
            folder: self.state.file().and(self.current_file()).and_then(Path::parent).map(|p| p.display().to_string()),
            file: self.state.file().cloned(),
            dimensions: self.state.size(),
        }
    }

    /// The title bar with the commands in it.
    fn toolbar(&self) -> Toolbar {
        Toolbar {
            focus: self.focus.clone(),
            file_name: self.state.file_name().map(|n| n.to_owned().into()),
            has_image: self.current.is_some(),
            has_file: self.current_file().is_some(),
            tips: [
                self.tip(t("common.edit"), "cropImage"),
                self.tip(t("action.rotateRight"), "rotateRight"),
                self.tip(t("common.delete"), "deleteImage"),
                self.tip(t("common.print"), "printImage"),
            ],
            more: crate::menu::more(),
        }
    }

    fn edit_bar(&self, status: EditStatus, cx: &Context<Self>) -> EditBar {
        EditBar {
            marking: self.edit_tab() == Some(EditTab::Markup),
            shell: cx.entity().downgrade(),
            focus: self.focus.clone(),
            file_name: self.state.file_name().map(|n| n.to_owned().into()),
            status,
            tips: [
                t("bar.back").into(),
                self.tip(t("common.undo"), "undo"),
                self.tip(t("common.redo"), "redo"),
            ],
            more: crate::menu::editing(),
            save: crate::menu::saving(),
        }
    }

    pub fn picking(&self) -> &ColorPicking {
        &self.picking
    }

    /// Side panel of the colour picker: the codes of the pixel under the cursor.
    fn render_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rows: Vec<(&str, String)> = match self.picking.hover() {
            Some(h) => vec![
                (t("picker.position"), format!("{}, {}", h.x, h.y)),
                ("HEX", h.codes.hex.clone()),
                ("RGB", h.codes.rgb.clone()),
                ("HSL", h.codes.hsl.clone()),
                ("HSV", h.codes.hsv.clone()),
                ("CMYK", h.codes.cmyk.clone()),
                ("CIELAB", h.codes.cielab.clone()),
            ],
            None => Vec::new(),
        };
        let swatch = self.picking.hover().map(|h| {
            gpui_kit::rgba(
                u32::from(h.color.r) << 24 | u32::from(h.color.g) << 16 | u32::from(h.color.b) << 8 | u32::from(h.color.a),
            )
        });
        let mut panel = div()
            .id("picker")
            .test_support()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(260.))
            .p_3()
            .border_l_1()
            .border_color(theme.border)
            .child(t("picker.title"));
        if let Some(c) = swatch {
            panel = panel.child(div().h(px(40.)).w_full().rounded_sm().border_1().border_color(theme.border).bg(c));
        }
        if rows.is_empty() {
            panel = panel.child(div().text_color(theme.muted_foreground).child(t("picker.hint")));
        }
        for (name, value) in rows {
            panel = panel.child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_color(theme.muted_foreground).child(name))
                    .child(value),
            );
        }
        panel
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.controls.end_drag();
        self.cropping.end_drag();
        self.finish_stroke(cx);
    }

    fn on_drop(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if let Some(path) = paths.first() {
            self.open_path(path.clone(), cx);
        }
    }

    fn render_empty(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(t("status.empty_hint"))
    }
}

impl Render for ViewerShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active()
                    && let Some(surface) = &this.surface
                {
                    // the window is redrawn after an activation change, which reads the profile
                    surface.borrow_mut().recheck_screen();
                }
            })
        });
        // here, not in apply_config: the theme can change under a running window
        if let Some(surface) = &self.surface {
            let c = cx.theme().background.to_rgb();
            let theme = [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
            surface.borrow_mut().set_backdrop(Backdrop::from_config(&self.config, theme));
        }
        // the system's name for the window: its task list shows it, whoever draws the frame
        let title = self.state.title();
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        self.sync_slider(window, cx);
        self.sync_exposure_slider(window, cx);
        self.sync_straighten_slider(window, cx);
        self.sync_enhance_sliders(window, cx);
        self.sync_filter_tiles(window, cx);
        if !self.close_guarded {
            self.close_guarded = true;
            let shell = cx.entity().downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                shell.update(cx, |this, cx| this.allow_close(window, cx)).unwrap_or(true)
            });
        }
        let editing = self.edit_status();
        // edit mode has its title bar in full screen too
        set_sheet_top(window.is_fullscreen() && editing.is_none(), cx);
        // the strip would be in the way of a slideshow
        let strip = self.folder.as_ref().filter(|_| {
            self.filmstrip_open && !self.is_slideshow() && self.current.is_some() && editing.is_none()
        });
        if let Some(folder) = strip {
            let (files, index, tone) = (folder.files().clone(), folder.index(), self.config.tone_map);
            self.filmstrip.update(cx, |f, cx| f.sync(&files, index, tone, cx));
        }
        let strip = strip.map(|_| self.filmstrip.clone());
        let full_screen = window.is_fullscreen();
        let body = match (&self.surface, self.state.is_empty()) {
            (Some(surface), false) => div()
                .id("canvas")
                .test_support()
                .flex_1()
                .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| this.on_scroll(e, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                .on_mouse_move(cx.listener(|this, e, _, cx| this.on_mouse_move(e, cx)))
                .child(viewer_canvas(surface.clone(), self.frame_cache.clone(), self.canvas_inset()))
                .children(self.render_brush(cx))
                .child(drag_tracker(cx.entity().downgrade()))
                .when(self.is_brushing(), |canvas| canvas.cursor_crosshair())
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over && !this.brush.is_drawing() {
                        this.point_brush(None, cx);
                    }
                }))
                .into_any_element(),
            _ => self.render_empty(cx).into_any_element(),
        };
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &ZoomIn, _, cx| {
                    this.with_viewport(cx, |c, vp| c.zoom_in(vp))
                }),
            )
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.with_viewport(cx, |c, vp| c.zoom_out(vp))
            }))
            .on_action(
                cx.listener(|this, _: &FitToWindow, _, cx| {
                    this.with_viewport(cx, |c, vp| c.fit(vp))
                }),
            )
            .on_action(cx.listener(|this, _: &PanLeft, _, cx| {
                this.with_viewport(cx, |c, vp| c.pan_steps(vp, -1.0, 0.0))
            }))
            .on_action(cx.listener(|this, _: &PanRight, _, cx| {
                this.with_viewport(cx, |c, vp| c.pan_steps(vp, 1.0, 0.0))
            }))
            .on_action(cx.listener(|this, _: &PanUp, _, cx| {
                this.with_viewport(cx, |c, vp| c.pan_steps(vp, 0.0, -1.0))
            }))
            .on_action(cx.listener(|this, _: &PanDown, _, cx| {
                this.with_viewport(cx, |c, vp| c.pan_steps(vp, 0.0, 1.0))
            }))
            .on_action(cx.listener(|this, _: &DeleteImage, window, cx| this.confirm_delete(window, cx)))
            .on_action(cx.listener(|this, _: &RotateLeft, _, cx| this.turn(Transform::RotateLeft, cx)))
            .on_action(cx.listener(|this, _: &RotateRight, _, cx| this.turn(Transform::RotateRight, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &CopyImage, _, cx| this.copy_image(cx)))
            .on_action(cx.listener(|this, _: &ShowInExplorer, _, cx| this.show_in_explorer(cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)))
            .on_action(cx.listener(|this, _: &RunExternalTool, _, cx| {
                let first = this.config.external_tools.first().map(|t| t.id.clone());
                match first {
                    Some(id) => this.run_external_tool(&id, cx),
                    None => {
                        this.state.set_notice(t("status.no_external_tool"));
                        cx.notify();
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &ResizeImage, window, cx| this.open_resize(window, cx)))
            .on_action(cx.listener(|this, _: &PrintImage, window, cx| this.open_print(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleCrop, window, cx| this.toggle_edit(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleColorPicker, window, cx| {
                this.leave_editing(|this, _, cx| this.toggle_color_picker(cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| {
                this.leave_editing(|this, _, cx| this.prompt_open(cx), window, cx)
            }))
            // the keys go back to the image: the button or menu they came from may keep them
            .on_action(cx.listener(|this, _: &SaveImage, window, cx| {
                this.focus_handle().focus(window, cx);
                this.save_image(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OverwriteImage, window, cx| {
                this.focus_handle().focus(window, cx);
                this.save_over(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextImage, window, cx| {
                this.leave_editing(|this, _, cx| this.open_next(cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousImage, window, cx| {
                this.leave_editing(|this, _, cx| this.open_previous(cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &PlayPause, window, cx| {
                // Space also presses a focused button, so only take it when it means something
                if this.animation.is_some() && this.focus.is_focused(window) {
                    this.toggle_play(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousFrame, _, cx| this.step_frame(-1, cx)))
            .on_action(cx.listener(|this, _: &NextFrame, _, cx| this.step_frame(1, cx)))
            .on_action(cx.listener(|this, _: &ImageInfo, window, cx| {
                this.leave_editing(|this, _, cx| this.toggle_info(cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleFilmstrip, _, cx| this.toggle_filmstrip(cx)))
            .on_action(cx.listener(|this, _: &ToggleProjector, window, cx| this.toggle_projector(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSlideshow, window, cx| {
                this.leave_editing(|this, window, cx| this.toggle_slideshow(window, cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FullScreen, window, cx| this.toggle_full_screen(window, cx)))
            // not a bound hotkey: Escape leaves edit mode, a slideshow or full screen
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && (this.editing.is_some() || window.is_fullscreen() || this.is_slideshow()) {
                    if this.editing.is_some() {
                        this.leave_editing(|_, _, _| {}, window, cx);
                    } else if this.is_slideshow() {
                        this.stop_slideshow(cx);
                    } else {
                        this.toggle_full_screen(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let paths = paths.paths().to_vec();
                this.leave_editing(move |this, _, cx| this.on_drop(&paths, cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ActualSize, _, cx| {
                this.with_viewport(cx, |c, vp| c.actual_size(vp, None))
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // edit mode keeps its bar in full screen: Back and Save live there
            .children(match editing {
                Some(status) => Some(self.edit_bar(status, cx).render(window).into_any_element()),
                None => (!full_screen).then(|| self.toolbar().render(window).into_any_element()),
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_1()
                            .overflow_hidden()
                            .child(body)
                            .children(self.render_crop_overlay())
                            .children(self.render_repair_hint(cx)),
                    )
                    .children(self.picking.is_active().then(|| self.render_picker(cx)))
                    .children(editing.is_some().then(|| self.render_edit_panel(window, cx)))
                    .children(self.info_open.then(|| self.info_panel().render(cx))),
            )
            .children(strip)
            .child(self.bottom_bar(window, cx).render(window, cx))
    }
}

/// Side sheets start below the title bar, when there is one.
pub(crate) fn set_sheet_top(full_screen: bool, cx: &mut gpui_kit::App) {
    let top = if full_screen { px(0.) } else { crate::toolbar::HEIGHT };
    if cx.theme().sheet.margin_top != top {
        Theme::global_mut(cx).sheet.margin_top = top;
    }
}

/// Draws nothing; forwards the window's drag and release events to the shell.
fn drag_tracker(shell: WeakEntity<ViewerShell>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window: &mut Window, _| {
            let on_move = shell.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && e.dragging() {
                    on_move.update(cx, |this, cx| this.on_drag(e.position, cx)).ok();
                }
            });
            let on_up = shell.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                    on_up.update(cx, |this, cx| this.end_drag(cx)).ok();
                }
            });
        },
    )
    .absolute()
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
