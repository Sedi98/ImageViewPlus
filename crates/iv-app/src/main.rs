// a GUI program: without this a release build opens a console window beside the viewer
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use gpui_kit::{AppContext as _, TaskExt as _};
use iv_config::{Config, ConfigStore, PORTABLE_MARKER, resolve_config_dir, user_config_dir};
use iv_shell::{StartupError, ViewerShell};

/// `config.json` in the portable folder beside the exe, else in the user's app-data folder.
/// An unwritable portable folder is fatal, not a silent fallback; the
/// message is for the error window.
fn load_config() -> Result<(Config, ConfigStore), String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default();
    let default_dir = user_config_dir(|name| std::env::var_os(name))
        .map(|dir| dir.join("ImageViewPlus"))
        .unwrap_or_else(|| exe_dir.clone());
    match resolve_config_dir(&exe_dir, &default_dir) {
        Ok(dir) => {
            let mut store = ConfigStore::new(dir.join("config.json"));
            Ok((store.load(), store))
        }
        Err(e) => Err(format!(
            "ImageViewPlus runs in portable mode, but it cannot write to its folder:\n{}\n\n{e}\n\n\
             Move the program to a folder you can write to, or delete the {PORTABLE_MARKER} file there \
             to keep the settings in your user profile.",
            exe_dir.display()
        )),
    }
}

/// Show why the viewer cannot start, then leave with a failure code.
fn fail(message: String) -> ! {
    gpui_kit::application()
        .with_assets(iv_shell::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let options = StartupError::window_options(cx);
            gpui_kit::open_window(options, cx, move |window, cx| {
                iv_shell::follow_system_theme(window, cx);
                cx.new(|_| StartupError::new(message))
            })
                .detach_and_log_err(cx);
        });
    std::process::exit(1);
}

fn main() {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let (config, store) = match load_config() {
        Ok(loaded) => loaded,
        Err(message) => fail(message),
    };
    let store = std::cell::Cell::new(Some(store));
    gpui_kit::application()
        .with_assets(iv_shell::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            iv_shell::init(cx);
            let options = ViewerShell::window_options(cx);
            gpui_kit::open_window(options, cx, move |window, cx| {
                iv_shell::follow_system_theme(window, cx);
                let shell = cx.new(|cx| {
                    let mut shell = ViewerShell::new(cx);
                    if let Some(store) = store.take() {
                        shell.set_store(store);
                    }
                    shell.apply_config(&config, cx);
                    if let Some(path) = initial {
                        shell.open_path(path, cx);
                    }
                    shell
                });
                let focus = shell.read(cx).focus_handle();
                focus.focus(window, cx);
                shell
            })
            .detach_and_log_err(cx);
        });
}
