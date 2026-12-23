//! Main window of the viewer: title bar, canvas area, status bar.

/// The name the desktop knows the program by: Linux finds the windows' icon through it, so it is
/// also the name of the `.desktop` file.
pub const APP_ID: &str = "imageviewplus";

mod actions;
mod appearance;
mod assets;
mod backdrop;
mod bottom_bar;
mod brush;
mod canvas_surface;
mod controls;
mod cropping;
mod crop_ops;
mod displayed;
mod turning;
mod edit_bar;
mod edit_panel;
mod editing;
mod file_ops;
mod filmstrip;
mod folder;
mod frame;
mod hdr_panel;
mod info_panel;
mod loader;
mod menu;
mod picking;
mod print_panel;
mod printing;
mod projector;
mod resize_panel;
mod save_ops;
mod save_panel;
mod saving;
mod screen;
mod resizing;
mod settings_panel;
mod shell_state;
mod slideshow;
mod preview;
mod straightening;
mod enhancing;
mod enhance_panel;
mod stylizing;
mod stylize_panel;
mod repairing;
mod repair_panel;
mod marking;
mod markup_panel;
mod startup_error;
mod thumbnails;
mod toolbar;
mod viewer_canvas;
mod viewer_shell;

pub use actions::{
    ActualSize, CONTEXT, FitToWindow, NextImage, OpenFile, OverwriteImage, SaveImage, OpenSettings, PanDown, PanLeft,
    PanRight, PanUp, PreviousImage, ToggleColorPicker, ToggleCrop, ResizeImage, PrintImage, RunExternalTool, PlayPause, PreviousFrame, NextFrame, DeleteImage, CopyImage, ShowInExplorer, ImageInfo, FullScreen, ToggleFilmstrip, ToggleSlideshow, ToggleProjector, RotateLeft, RotateRight, Undo, Redo, ZoomIn, ZoomOut, apply_hotkeys, init,
};
pub use appearance::follow_system_theme;
pub use assets::Assets;
pub use backdrop::Backdrop;
pub use canvas_surface::{CanvasSurface, Frame};
pub use controls::{Controls, PAN_STEP, WHEEL_NOTCH};
pub use cropping::{Cropping, Handle};
pub use editing::EditStatus;
pub use edit_panel::EditTab;
pub use filmstrip::Filmstrip;
pub use folder::FolderList;
pub use loader::{Loaded, load};
pub use menu::{MenuEntry, more as more_menu};
pub(crate) use print_panel::PrintPanel;
pub use picking::{ColorPicking, Hover};
pub use resize_panel::ResizePanel;
pub use resizing::{ResizeModel, Unit, field_text};
pub use settings_panel::SettingsPanel;
pub use saving::save_file_name;
pub use shell_state::{FileInfo, ShellState, StatusPart};
pub use slideshow::SLIDE_TIME;
pub use thumbnails::{Cache as ThumbnailCache, MAX_SIDE as THUMBNAIL_SIDE, Thumbnail, shrink as shrink_to_thumbnail};
pub use startup_error::StartupError;
pub use viewer_canvas::{SharedSurface, viewer_canvas};
pub use viewer_shell::ViewerShell;
