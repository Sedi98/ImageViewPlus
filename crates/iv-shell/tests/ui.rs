use std::path::{Path, PathBuf};
use iv_tools::transform::Transform;
use std::sync::Arc;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, ScrollDelta, TestAppContext, point, px, size};
use iv_core::{PixelBuffer, PixelFormat};
use iv_shell::{EditTab, ViewerShell};
use iv_tools::enhance::Adjustment;
use iv_tools::stylize::{Filter, stylize};

fn image(w: u32, h: u32) -> Arc<PixelBuffer> {
    let data = [10u8, 120, 200, 255]
        .iter()
        .copied()
        .cycle()
        .take((w * h * 4) as usize)
        .collect();
    Arc::new(PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap())
}

fn open(
    cx: &mut TestAppContext,
    with_image: bool,
) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        iv_shell::init(cx);
    });
    let mut content = None;
    let window = cx.open_window(size(px(800.), px(600.)), |window, cx| {
        let shell = cx.new(|cx| {
            let mut shell = ViewerShell::new(cx);
            if with_image {
                shell.show_image("a.png", image(2000, 1000), cx);
            }
            shell
        });
        shell.read(cx).focus_handle().focus(window, cx);
        content = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    (window.into(), content.expect("the window ran its builder"))
}

fn factor(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> Option<f64> {
    cx.update(|cx| shell.read(cx).zoom_factor())
}

#[gpui_kit::test]
fn keyboard_shortcuts_drive_the_zoom(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let fit = factor(cx, &shell).unwrap();
    assert!(
        fit < 1.0,
        "a 2000 px image in an 800 px window is shrunk, got {fit}"
    );

    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-=", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let zoomed = factor(cx, &shell).unwrap();
    assert!(zoomed > fit);

    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-1", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(factor(cx, &shell), Some(1.0));

    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-0", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!((factor(cx, &shell).unwrap() - fit).abs() < 1e-9);
}

#[gpui_kit::test]
fn shortcuts_without_an_image_do_nothing(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-=", cx);
    })
    .unwrap();
    assert_eq!(factor(cx, &shell), None);
}

#[gpui_kit::test]
fn wheel_zooms_and_double_click_toggles(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let fit = factor(cx, &shell).unwrap();

    cx.update_window(handle, |_, window, cx| {
        window.scroll("canvas", ScrollDelta::Lines(point(0., 1.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(factor(cx, &shell).unwrap() > fit, "wheel up zooms in");

    cx.update_window(handle, |_, window, cx| {
        window.double_click("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(factor(cx, &shell), Some(1.0), "double-click goes to 100%");

    cx.update_window(handle, |_, window, cx| {
        window.double_click("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(
        (factor(cx, &shell).unwrap() - fit).abs() < 1e-9,
        "and back to fit"
    );
}

#[gpui_kit::test]
fn dragging_pans_at_100_percent(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-1", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let before = cx.update(|cx| shell.read(cx).pan_offset());
    cx.update_window(handle, |_, window, cx| {
        let c = window.find("canvas").bounds().center();
        window.drag(c, c + point(px(-60.), px(0.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    let after = cx.update(|cx| shell.read(cx).pan_offset());
    assert!(
        after.0 > before.0,
        "dragging left moves the view right: {before:?} -> {after:?}"
    );
}

// ---- 8.4: opening files ----

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("iv-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn png(&self, name: &str, w: u32, h: u32) -> PathBuf {
        let path = self.0.join(name);
        image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]))
            .save(&path)
            .unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_path(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, path: &Path) {
    shell.update(cx, |s, cx| s.open_path(path.to_path_buf(), cx));
    settle(cx);
}

fn settle(cx: &mut TestAppContext) {
    // the decode runs on a worker thread; wait until its result has been applied
    cx.executor().allow_parking();
    cx.run_until_parked();
}

fn status(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> (String, String) {
    cx.update(|cx| {
        let state = shell.read(cx).state();
        (state.title(), state.status())
    })
}

#[gpui_kit::test]
fn opening_a_file_shows_it_and_scans_the_folder(cx: &mut TestAppContext) {
    let dir = TempDir::new("open");
    dir.png("b10.png", 30, 20);
    let b2 = dir.png("b2.png", 40, 10);
    dir.png("a1.png", 10, 10);
    let (_handle, shell) = open(cx, false);
    open_path(cx, &shell, &b2);
    assert_eq!(
        status(cx, &shell),
        (
            "b2.png - ImageViewPlus".to_string(),
            "2 / 3  -  40 x 10".to_string()
        )
    );
}

#[gpui_kit::test]
fn next_and_previous_walk_the_folder_with_wraparound(cx: &mut TestAppContext) {
    let dir = TempDir::new("walk");
    let a = dir.png("a.png", 10, 10);
    dir.png("b.png", 20, 10);
    let (_handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);

    shell.update(cx, |s, cx| s.open_next(cx));
    settle(cx);
    assert_eq!(status(cx, &shell).1, "2 / 2  -  20 x 10");
    shell.update(cx, |s, cx| s.open_next(cx));
    settle(cx);
    assert_eq!(
        status(cx, &shell).1,
        "1 / 2  -  10 x 10",
        "wraps to the first"
    );
    shell.update(cx, |s, cx| s.open_previous(cx));
    settle(cx);
    assert_eq!(
        status(cx, &shell).1,
        "2 / 2  -  20 x 10",
        "wraps to the last"
    );
}

#[gpui_kit::test]
fn a_bad_file_reports_the_error_and_keeps_the_current_image(cx: &mut TestAppContext) {
    let dir = TempDir::new("bad");
    let good = dir.png("good.png", 10, 10);
    let bad = dir.0.join("bad.png");
    std::fs::write(&bad, b"not an image").unwrap();
    let (_handle, shell) = open(cx, false);
    open_path(cx, &shell, &good);
    open_path(cx, &shell, &bad);
    let (title, status) = status(cx, &shell);
    assert_eq!(title, "good.png - ImageViewPlus");
    assert!(status.starts_with("Cannot open: bad.png"), "{status}");
    assert!(
        cx.update(|cx| shell.read(cx).zoom_factor()).is_some(),
        "the old image is still shown"
    );
}

#[gpui_kit::test]
fn a_missing_file_is_an_error_not_a_panic(cx: &mut TestAppContext) {
    let (_handle, shell) = open(cx, false);
    open_path(cx, &shell, Path::new("Z:/no/such/file.png"));
    assert!(status(cx, &shell).1.starts_with("Cannot open: file.png"));
}

#[gpui_kit::test]
fn navigation_without_a_folder_does_nothing(cx: &mut TestAppContext) {
    let (_handle, shell) = open(cx, false);
    shell.update(cx, |s, cx| {
        s.open_next(cx);
        s.open_previous(cx);
    });
    settle(cx);
    assert_eq!(status(cx, &shell).1, "No image");
}

#[gpui_kit::test]
fn arrow_keys_navigate(cx: &mut TestAppContext) {
    let dir = TempDir::new("keys");
    let a = dir.png("a.png", 10, 10);
    dir.png("b.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    cx.update_window(handle, |_, window, cx| window.press("right", cx))
        .unwrap();
    settle(cx);
    assert_eq!(status(cx, &shell).1, "2 / 2  -  20 x 10");
    cx.update_window(handle, |_, window, cx| window.press("left", cx))
        .unwrap();
    settle(cx);
    assert_eq!(status(cx, &shell).1, "1 / 2  -  10 x 10");
}

#[gpui_kit::test]
fn only_the_latest_request_is_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("race");
    let a = dir.png("a.png", 10, 10);
    let b = dir.png("b.png", 20, 10);
    let (_handle, shell) = open(cx, false);
    shell.update(cx, |s, cx| {
        s.open_path(a.clone(), cx);
        s.open_path(b.clone(), cx);
    });
    settle(cx);
    assert_eq!(status(cx, &shell).0, "b.png - ImageViewPlus");
}

#[gpui_kit::test]
fn applying_a_config_keeps_the_image_and_redraws(cx: &mut TestAppContext) {
    use iv_config::Config;
    use iv_hdr::{ToneOptions, Operator};
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let config = Config {
        tone_map: ToneOptions {
            operator: Operator::Filmic,
            exposure: 1.0,
            ..ToneOptions::default()
        },
        ..Config::default()
    };
    shell.update(cx, |s, cx| s.apply_config(&config, cx));
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert!(
        factor(cx, &shell).is_some(),
        "the photo is still shown, not reloaded"
    );
    assert_eq!(status(cx, &shell).0, "a.png - ImageViewPlus");
}

#[gpui_kit::test]
fn the_status_bar_stays_inside_the_window_with_an_image(cx: &mut TestAppContext) {
    // layout guard in the test window; the real bug (window larger than the work area) was in the window options, not here
    for (w, h) in [(2000, 1000), (300, 5000), (40, 40)] {
        let (handle, shell) = open(cx, false);
        shell.update(cx, |s, cx| s.show_image("a.png", image(w, h), cx));
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let status = window.find("status").bounds();
            assert!(
                status.bottom() <= px(600.),
                "{w}x{h}: status bar at {:?}, window is 600 high",
                status
            );
            assert!(status.size.height > px(0.));
        })
        .unwrap();
    }
}

fn press(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, keys: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.press(keys, cx);
        window.render_frame(cx);
    })
    .unwrap();
}

fn config_with_hotkeys(pairs: &[(&str, &str)]) -> iv_config::Config {
    iv_config::Config {
        hotkeys: pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
        ..iv_config::Config::default()
    }
}

#[gpui_kit::test]
fn rebinding_moves_the_shortcut_and_drops_the_old_key(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    let fit = factor(cx, &shell).unwrap();

    let config = config_with_hotkeys(&[("zoomIn", "Ctrl+Shift+Z")]);
    shell.update(cx, |s, cx| s.apply_config(&config, cx));

    press(cx, handle, "ctrl-=");
    assert_eq!(factor(cx, &shell), Some(fit), "the old key is dead");
    press(cx, handle, "ctrl-shift-z");
    assert!(factor(cx, &shell).unwrap() > fit, "the new key works");

    // back to defaults: the old key returns, the custom one stops
    let zoomed = factor(cx, &shell).unwrap();
    shell.update(cx, |s, cx| s.apply_config(&iv_config::Config::default(), cx));
    press(cx, handle, "ctrl-shift-z");
    assert_eq!(factor(cx, &shell), Some(zoomed));
    press(cx, handle, "ctrl-=");
    assert!(factor(cx, &shell).unwrap() > zoomed);
}

#[gpui_kit::test]
fn a_conflict_is_reported_and_the_user_key_wins(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    let config = config_with_hotkeys(&[("zoomIn", "Right"), ("openFile", "Banana")]);
    shell.update(cx, |s, cx| s.apply_config(&config, cx));
    cx.update(|cx| {
        let h = shell.read(cx).hotkeys();
        assert_eq!(h.conflicts.len(), 1);
        assert_eq!((h.conflicts[0].kept, h.conflicts[0].dropped), ("zoomIn", "nextImage"));
        assert_eq!(h.ignored.len(), 1, "unparseable hotkey is reported");
    });
}

#[gpui_kit::test]
fn pan_keys_move_a_zoomed_view(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, false);
    // taller than the (2x scaled) test window, so both axes overflow at 100%
    shell.update(cx, |s, cx| s.show_image("tall.png", image(4000, 4000), cx));
    press(cx, handle, "ctrl-1");
    let (x0, y0) = cx.update(|cx| shell.read(cx).pan_offset());
    press(cx, handle, "shift-right");
    let (x1, _) = cx.update(|cx| shell.read(cx).pan_offset());
    assert!(x1 > x0, "shift-right pans right");
    press(cx, handle, "shift-down");
    let (_, y1) = cx.update(|cx| shell.read(cx).pan_offset());
    assert!(y1 > y0, "shift-down pans down");
}

#[gpui_kit::test]
fn sort_order_setting_reverses_navigation_live(cx: &mut TestAppContext) {
    let (_handle, shell) = open(cx, false);
    let dir = TempDir::new("sortcfg");
    let a = dir.png("a.png", 4, 4);
    dir.png("b.png", 4, 4);
    dir.png("c.png", 4, 4);
    open_path(cx, &shell, &a);
    settle(cx);
    let config = iv_config::Config { sort_descending: true, ..Default::default() };
    shell.update(cx, |s, cx| s.apply_config(&config, cx));
    shell.update(cx, |s, cx| s.open_next(cx));
    settle(cx);
    assert_eq!(status(cx, &shell).0, "c.png - ImageViewPlus", "next from a is c when descending");
}

#[gpui_kit::test]
fn update_config_saves_and_a_failed_save_shows_in_the_status(cx: &mut TestAppContext) {
    let (_handle, shell) = open(cx, true);
    let dir = TempDir::new("savecfg");
    let path = dir.0.join("sub").join("config.json");
    shell.update(cx, |s, _| s.set_store(iv_config::ConfigStore::new(&path)));
    shell.update(cx, |s, cx| s.update_config(|c| c.zoom_speed = 3.0, cx));
    let saved = iv_config::ConfigStore::new(&path).load();
    assert_eq!(saved.zoom_speed, 3.0);

    // a store whose folder is a file cannot save: the error is visible, the setting stays applied
    let blocker = dir.png("block.png", 1, 1);
    shell.update(cx, |s, _| s.set_store(iv_config::ConfigStore::new(blocker.join("config.json"))));
    shell.update(cx, |s, cx| s.update_config(|c| c.zoom_speed = 4.0, cx));
    assert!(status(cx, &shell).1.contains("Cannot save settings"), "{:?}", status(cx, &shell));
    cx.update(|cx| assert_eq!(shell.read(cx).config().zoom_speed, 4.0));
}

fn panel(
    cx: &mut TestAppContext,
    handle: gpui_kit::AnyWindowHandle,
    shell: &Entity<ViewerShell>,
) -> Entity<iv_shell::SettingsPanel> {
    cx.update_window(handle, |_, window, cx| {
        let config = shell.read(cx).config().clone();
        let weak = shell.downgrade();
        cx.new(|cx| iv_shell::SettingsPanel::new(weak, config, window, cx))
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_settings_shortcut_opens_a_sheet(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (handle, _shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    press(cx, handle, "ctrl-,");
    let open = cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap();
    assert!(open, "ctrl-, opens the settings sheet, even with no image");
}

#[gpui_kit::test]
fn panel_edits_apply_and_save_through_the_shell(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    let dir = TempDir::new("panelcfg");
    let path = dir.0.join("config.json");
    shell.update(cx, |s, _| s.set_store(iv_config::ConfigStore::new(&path)));
    let panel = panel(cx, handle, &shell);
    shell.update(cx, |s, cx| s.set_tone_mode(iv_hdr::Operator::Filmic, cx));

    panel.update(cx, |p, cx| {
        p.set_checkerboard(false, cx);
        p.set_sort_descending(true, cx);
        p.set_background_text("#102030", true, cx);
    });
    let saved = iv_config::ConfigStore::new(&path).load();
    assert!(!saved.show_checkerboard && saved.sort_descending);
    assert_eq!(saved.tone_map.operator, iv_hdr::Operator::Filmic);
    assert_eq!(saved.background, Some([0x10, 0x20, 0x30]));
    cx.update(|cx| assert_eq!(shell.read(cx).config(), &saved, "the shell holds what was saved"));
    panel.read_with(cx, |p, _| assert_eq!(p.config(), &saved));

    // junk is flagged and changes nothing
    panel.update(cx, |p, cx| p.set_background_text("#12", true, cx));
    panel.read_with(cx, |p, _| {
        assert!(!p.background_is_valid());
        assert_eq!(p.config().background, Some([0x10, 0x20, 0x30]));
    });
}

#[gpui_kit::test]
fn a_chosen_theme_outlasts_the_system_and_is_saved(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    use iv_config::ThemeChoice;

    let (handle, shell) = open(cx, true);
    let dir = TempDir::new("theme");
    let path = dir.0.join("config.json");
    shell.update(cx, |s, _| s.set_store(iv_config::ConfigStore::new(&path)));
    let follow = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| iv_shell::follow_system_theme(window, cx)).unwrap();
    };
    follow(cx);
    let panel = panel(cx, handle, &shell);

    panel.update(cx, |p, cx| p.set_theme(ThemeChoice::Dark, cx));
    cx.update(|cx| assert!(cx.theme().is_dark()));
    assert_eq!(iv_config::ConfigStore::new(&path).load().theme, ThemeChoice::Dark);
    // the system is light; asking it again must not undo the choice
    follow(cx);
    cx.update(|cx| assert!(cx.theme().is_dark()));

    panel.update(cx, |p, cx| p.set_theme(ThemeChoice::System, cx));
    cx.update(|cx| assert!(!cx.theme().is_dark()));
}

#[gpui_kit::test]
fn capturing_a_key_rebinds_it_for_real(cx: &mut TestAppContext) {
    use gpui_kit::Keystroke;
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    let fit = factor(cx, &shell).unwrap();
    let panel = panel(cx, handle, &shell);
    let ks = |s: &'static str| Keystroke::parse(s).unwrap();

    // not capturing: key presses are not used
    assert!(!panel.update(cx, |p, cx| p.capture(&ks("a"), cx)));

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.begin_capture("zoomIn", window, cx))
    })
    .unwrap();
    assert_eq!(panel.read_with(cx, |p, _| p.capturing()), Some("zoomIn"));
    // a modifier on its own keeps waiting
    assert!(panel.update(cx, |p, cx| p.capture(&ks("ctrl"), cx)));
    assert_eq!(panel.read_with(cx, |p, _| p.capturing()), Some("zoomIn"));
    assert!(panel.update(cx, |p, cx| p.capture(&ks("ctrl-shift-z"), cx)));
    assert_eq!(panel.read_with(cx, |p, _| p.capturing()), None);
    assert_eq!(panel.read_with(cx, |p, _| p.config().hotkeys["zoomIn"].clone()), "Ctrl+Shift+Z");
    // closing the sheet gives the focus back to the viewer; do that by hand here
    cx.update_window(handle, |_, window, cx| shell.read(cx).focus_handle().focus(window, cx))
        .unwrap();
    press(cx, handle, "ctrl-=");
    assert_eq!(factor(cx, &shell), Some(fit), "the old key is dead");
    press(cx, handle, "ctrl-shift-z");
    assert!(factor(cx, &shell).unwrap() > fit, "the captured key works");

    // Esc cancels without a change; Delete unbinds
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.begin_capture("openFile", window, cx))
    })
    .unwrap();
    panel.update(cx, |p, cx| p.capture(&ks("escape"), cx));
    assert_eq!(panel.read_with(cx, |p, _| p.capturing()), None);
    assert!(!panel.read_with(cx, |p, _| p.config().hotkeys.contains_key("openFile")));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.begin_capture("openFile", window, cx))
    })
    .unwrap();
    panel.update(cx, |p, cx| p.capture(&ks("delete"), cx));
    cx.update(|cx| assert!(shell.read(cx).hotkeys().for_action("openFile").is_empty()));

    // reset brings the default back
    panel.update(cx, |p, cx| p.set_hotkey("openFile", None, cx));
    cx.update(|cx| assert_eq!(shell.read(cx).hotkeys().for_action("openFile").len(), 1));
}

// ---- 10.3: colour picker ----

#[gpui_kit::test]
fn colour_picker_follows_the_cursor_and_click_copies_hex(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-c", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).picking().is_active()));
    assert!(cx.update(|cx| shell.read(cx).picking().hover().is_none()), "nothing before the cursor moves");

    cx.update_window(handle, |_, window, cx| {
        window.hover("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let (pos, hex) = cx.update(|cx| {
        let s = shell.read(cx);
        let h = s.picking().hover().expect("the cursor is over the image").clone();
        ((h.x, h.y), h.codes.hex)
    });
    assert_eq!(hex, "#0A78C8FF");
    // the centre of the canvas shows the centre of a centred 2000 x 1000 image
    assert!(pos.0.abs_diff(1000) < 60 && pos.1.abs_diff(500) < 60, "{pos:?}");

    cx.update_window(handle, |_, window, cx| {
        window.click("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("#0A78C8FF"));
    assert!(cx.update(|cx| shell.read(cx).state().status().contains("Copied #0A78C8FF")));

    // off again: the panel goes and nothing is tracked
    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-shift-c", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).picking().hover().is_none()));
}

#[gpui_kit::test]
fn colour_picker_key_without_an_image_does_not_panic(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-c", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).picking().hover().is_none()));
}

// ---- 10.3: crop ----

/// Where the point (`fx`, `fy`) of the fitted 2000x1000 test picture is in the window, in
/// fractions of its size. The crop tool keeps 20 px free around the picture.
fn on_picture(window: &mut gpui_kit::Window, fx: f32, fy: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    let canvas = window.find("canvas").bounds();
    let width = (canvas.size.width - px(40.)).min((canvas.size.height - px(40.)) * 2.);
    canvas.center() + point(width * (fx - 0.5), width * 0.5 * (fy - 0.5))
}

/// Drag the frame's bottom right handle to the middle of the picture.
fn frame_the_top_left(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    let (corner, middle) = (on_picture(window, 1.0, 1.0), on_picture(window, 0.5, 0.5));
    window.drag(corner, middle, cx);
    window.render_frame(cx);
}

#[gpui_kit::test]
fn crop_drag_selects_and_apply_replaces_the_image(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-x", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).cropping().is_active()));
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert_eq!((sel.w, sel.h), (2000, 1000), "opens on the whole picture");

    cx.update_window(handle, |_, window, cx| frame_the_top_left(window, cx)).unwrap();
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert_eq!((sel.x, sel.y), (0, 0), "{sel:?}");
    assert!((sel.w - 1000).abs() <= 3 && (sel.h - 500).abs() <= 3, "{sel:?}");

    cx.update_window(handle, |_, window, cx| {
        window.click("crop-apply", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let (size, active, name) = cx.update(|cx| {
        let s = shell.read(cx);
        (s.state().size(), s.cropping().is_active(), s.state().file_name().map(str::to_owned))
    });
    assert_eq!(size, Some((sel.w as u32, sel.h as u32)));
    assert!(active, "cropping is one step of the edit; edit mode stays");
    assert_eq!(name.as_deref(), Some("a.png"));
}

#[gpui_kit::test]
fn crop_with_the_whole_picture_framed_is_no_step(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-x", cx);
        window.render_frame(cx);
        window.click("crop-apply", cx);
        window.render_frame(cx);
    })
    .unwrap();
    shell.update(cx, |s, cx| s.apply_crop(cx));
    assert_eq!(cx.update(|cx| shell.read(cx).state().size()), Some((2000, 1000)));
    assert!(!cx.update(|cx| shell.read(cx).edit_status()).unwrap().can_undo);
}

#[gpui_kit::test]
fn a_handle_is_grabbed_by_the_part_outside_the_picture(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    press(cx, handle, "ctrl-shift-x");
    cx.update_window(handle, |_, window, cx| {
        let outside = on_picture(window, 1.0, 1.0) + point(px(3.), px(3.));
        let middle = on_picture(window, 0.5, 0.5);
        window.drag(outside, middle, cx);
        window.render_frame(cx);
    })
    .unwrap();
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert_eq!((sel.x, sel.y), (0, 0), "{sel:?}");
    assert!(sel.w < 1100, "{sel:?}");
}

#[gpui_kit::test]
fn a_ratio_cell_frames_the_picture_and_turning_keeps_the_frame(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    press(cx, handle, "ctrl-shift-x");
    cx.update_window(handle, |_, window, cx| {
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let frame = |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).cropping().selection());
    let sel = frame(cx);
    assert_eq!((sel.x, sel.y, sel.w, sel.h), (500, 0, 1000, 1000));
    shell.update(cx, |s, cx| s.turn(Transform::RotateRight, cx));
    let sel = frame(cx);
    assert_eq!((sel.x, sel.y, sel.w, sel.h), (0, 500, 1000, 1000));
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!cx.update(|cx| shell.read(cx).cropping().has_pending()), "another step, another frame");
}

// ---- 10.3: resize ----

#[gpui_kit::test]
fn resize_sheet_opens_only_with_an_image_and_its_button_resizes(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (handle, _shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    press(cx, handle, "ctrl-shift-r");
    assert!(!cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap(), "no image, no sheet");

    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    press(cx, handle, "ctrl-shift-r");
    assert!(cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap());
    cx.update_window(handle, |_, window, cx| {
        window.click("unit-pct", cx);
        window.render_frame(cx);
        window.click("resize-apply", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    // 100 % of 2000 x 1000 keeps the size; the image was replaced by the resampled copy
    let (size, name) = cx.update(|cx| {
        let s = shell.read(cx);
        (s.state().size(), s.state().file_name().map(str::to_owned))
    });
    assert_eq!(size, Some((2000, 1000)));
    assert_eq!(name.as_deref(), Some("a.png"));
    assert!(cx.update(|cx| shell.read(cx).edit_status()).unwrap().dirty, "the resize is an unsaved edit");
    assert!(!cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap(), "the sheet closes");
}

#[gpui_kit::test]
fn apply_resize_changes_the_size_and_an_impossible_one_reports(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    shell.update(cx, |s, cx| s.apply_resize(1000, 500, iv_tools::resize::Resample::Bilinear, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| shell.read(cx).state().size()), Some((1000, 500)));
    shell.update(cx, |s, cx| s.apply_resize(40000, 40000, iv_tools::resize::Resample::Nearest, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| shell.read(cx).state().size()), Some((1000, 500)), "kept");
    assert!(cx.update(|cx| shell.read(cx).state().status().contains("Cannot resize")));
}

// ---- 10.4: external tools ----

#[gpui_kit::test]
fn external_command_uses_the_open_file_and_reports_problems(cx: &mut TestAppContext) {
    let dir = TempDir::new("ext");
    let a = dir.png("a b.png", 10, 10);
    let (handle, shell) = open(cx, false);
    let config = iv_config::Config {
        external_tools: vec![iv_config::ExternalTool {
            id: "viewer".into(),
            name: "Viewer".into(),
            executable: "definitely-not-a-program-iv".into(),
            arguments: "--open {file}".into(),
        }],
        ..Default::default()
    };
    shell.update(cx, |s, cx| s.apply_config(&config, cx));
    // nothing is open yet
    assert!(cx.update(|cx| shell.read(cx).external_command("viewer")).is_err());
    open_path(cx, &shell, &a);
    let (exe, args) = cx.update(|cx| shell.read(cx).external_command("VIEWER")).unwrap();
    assert_eq!(exe, "definitely-not-a-program-iv");
    assert_eq!(args, ["--open".to_string(), a.to_string_lossy().into_owned()]);
    assert!(cx.update(|cx| shell.read(cx).external_command("other")).is_err());

    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-shift-e", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).state().status().contains("Cannot start")));
}

#[gpui_kit::test]
fn the_external_tool_key_without_any_tool_explains(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-e", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).state().status().contains("No external tool")));
}

// ---- 11.5: printing ----

#[gpui_kit::test]
fn print_sheet_opens_only_with_an_image_and_its_buttons_work(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (handle, _shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    press(cx, handle, "ctrl-p");
    assert!(!cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap(), "no image, no sheet");

    let (handle, shell) = open(cx, true);
    // tall enough for the whole sheet: a control below the fold cannot be clicked
    cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(1600.)));
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    press(cx, handle, "ctrl-p");
    assert!(cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap());
    settle(cx);
    // every list: open it, take the next line, confirm
    for list in ["print-paper", "print-layout", "print-fit", "print-orientation", "print-margins"] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(list, cx);
            window.render_frame(cx);
        })
        .unwrap();
        press(cx, handle, "down");
        press(cx, handle, "enter");
        settle(cx);
    }
    assert!(cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap(), "changes keep the sheet open");

    // what was picked is what gets printed, and remembered
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("print-run", cx);
    })
    .unwrap();
    settle(cx);
    let saved = cx.update(|cx| shell.read(cx).config().tools.get("print").cloned()).expect("settings kept");
    let saved = iv_print::PrintSettings::from_json(&saved);
    let was = iv_print::PrintSettings::default();
    assert_ne!(saved.paper, was.paper);
    assert_ne!(saved.layout, was.layout);
    assert_ne!(saved.scaling, was.scaling);
    assert_ne!(saved.orientation, was.orientation);
    assert_ne!(saved.margins, was.margins);
}

#[gpui_kit::test]
fn a_print_job_keeps_the_settings_and_a_bad_printer_name_is_reported_without_running_anything(cx: &mut TestAppContext) {
    let (_handle, shell) = open(cx, true);
    let settings = iv_print::PrintSettings { printer: Some("bad\nname".into()), layout: iv_print::Layout::Four, copies: 2, ..Default::default() };
    shell.update(cx, |s, cx| s.run_print(settings.clone(), cx));
    settle(cx);
    let (_, note) = status(cx, &shell);
    assert!(note.contains("Cannot print") && note.contains("printer name"), "{note:?}");
    let saved = cx.update(|cx| shell.read(cx).config().tools.get("print").cloned()).expect("settings kept");
    assert_eq!(iv_print::PrintSettings::from_json(&saved), settings);
}

// ---- toolbar ----

#[gpui_kit::test]
fn the_more_menu_opens_without_breaking_the_hotkeys(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.hover("toolbar", cx); // panics if the element is missing
        window.click("toolbar-more", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.press("escape", cx); // closes the popup
        window.render_frame(cx);
    })
    .unwrap();
    // the viewer still owns its shortcuts after the menu closed
    cx.update_window(handle, |_, window, cx| {
        let focus = shell.read(cx).focus_handle();
        focus.focus(window, cx);
        window.press("ctrl-shift-c", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(cx.update(|cx| shell.read(cx).picking().is_active()));
}

#[gpui_kit::test]
fn the_edit_button_opens_and_back_closes_crop(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    for (button, expected) in [("toolbar-edit", true), ("edit-back", false)] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(button, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| shell.read(cx).cropping().is_active()), expected);
    }
}

#[gpui_kit::test]
fn rotating_from_the_view_opens_edit_mode_with_an_unsaved_turn(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("toolbar-rotate", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let now = |cx: &mut TestAppContext| {
        cx.update(|cx| (shell.read(cx).state().size(), shell.read(cx).edit_status().map(|s| s.dirty)))
    };
    assert_eq!(now(cx), (Some((1000, 2000)), Some(true)));
    // the panel button turns it back, and the keys work too
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("turn-left", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(now(cx).0, Some((2000, 1000)));
    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-l", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(now(cx).0, Some((1000, 2000)));
}

// ---- delete ----

/// Removes the file and remembers it; refuses when told to.
#[derive(Default)]
struct FakeTrash {
    refuse: bool,
    trashed: std::sync::Mutex<Vec<PathBuf>>,
}

impl iv_core::FileTrash for FakeTrash {
    fn trash(&self, path: &Path) -> iv_core::Result<()> {
        if self.refuse {
            return Err(iv_core::Error::Other("no Recycle Bin here".into()));
        }
        std::fs::remove_file(path)?;
        self.trashed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
}

/// Press Delete, then the dialogx27s Delete button when `confirm`, else Escape.
fn press_delete(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, confirm: bool) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("delete", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        if confirm {
            window.click("ok", cx);
        } else {
            window.press("escape", cx);
        }
    })
    .unwrap();
    settle(cx);
    // the dialog hands the focus back once it has animated out
    for _ in 0..2 {
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
        cx.run_until_parked();
    }
}

fn viewer_with_trash(
    cx: &mut TestAppContext,
    path: &Path,
    refuse: bool,
) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>, Arc<FakeTrash>) {
    let (handle, shell) = open(cx, false);
    let trash = Arc::new(FakeTrash { refuse, ..Default::default() });
    let used = trash.clone();
    shell.update(cx, |s, _| s.set_trash(used));
    open_path(cx, &shell, path);
    (handle, shell, trash)
}

#[gpui_kit::test]
fn delete_asks_first_then_shows_the_next_file_until_none_is_left(cx: &mut TestAppContext) {
    let dir = TempDir::new("delete");
    let a = dir.png("a.png", 10, 10);
    let b = dir.png("b.png", 20, 10);
    let (handle, shell, trash) = viewer_with_trash(cx, &a, false);

    press_delete(cx, handle, false);
    assert!(a.exists(), "escape cancels");

    press_delete(cx, handle, true);
    assert_eq!(*trash.trashed.lock().unwrap(), vec![a.clone()]);
    assert_eq!(status(cx, &shell).1, "1 / 1  -  20 x 10");

    press_delete(cx, handle, true);
    assert!(!b.exists());
    assert_eq!(status(cx, &shell), ("ImageViewPlus".to_string(), "No image".to_string()));
    assert_eq!(factor(cx, &shell), None);
    assert!(cx.update(|cx| shell.read(cx).current_file().is_none()));
}

#[gpui_kit::test]
fn a_failed_delete_keeps_the_file_on_screen_and_says_why(cx: &mut TestAppContext) {
    let dir = TempDir::new("delete-refused");
    let a = dir.png("a.png", 10, 10);
    let (handle, shell, _) = viewer_with_trash(cx, &a, true);
    press_delete(cx, handle, true);
    assert!(a.exists());
    let (title, note) = status(cx, &shell);
    assert_eq!(title, "a.png - ImageViewPlus");
    assert!(note.contains("Cannot delete a.png: no Recycle Bin here"), "{note}");
}

#[gpui_kit::test]
fn an_image_that_is_not_a_file_cannot_be_deleted(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    let trash = Arc::new(FakeTrash::default());
    let used = trash.clone();
    shell.update(cx, |s, _| s.set_trash(used));
    press_delete(cx, handle, false);
    assert!(!cx.update_window(handle, |_, window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap(), "nothing to ask about");
    assert!(trash.trashed.lock().unwrap().is_empty());
    assert_eq!(status(cx, &shell).0, "a.png - ImageViewPlus");
}

/// A 3-frame GIF of 2000 x 1000 px, 100 ms per frame, looping forever.
fn gif(dir: &TempDir, name: &str) -> PathBuf {
    use image::codecs::gif::{GifEncoder, Repeat};
    let path = dir.0.join(name);
    let mut enc = GifEncoder::new_with_speed(std::fs::File::create(&path).unwrap(), 30);
    enc.set_repeat(Repeat::Infinite).unwrap();
    for v in [0u8, 100, 200] {
        let img = image::RgbaImage::from_pixel(2000, 1000, image::Rgba([v, v, v, 255]));
        let delay = image::Delay::from_numer_denom_ms(100, 1);
        enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay)).unwrap();
    }
    path
}

fn pass(cx: &mut TestAppContext, ms: u64) {
    cx.executor().advance_clock(std::time::Duration::from_millis(ms));
    cx.run_until_parked();
}

fn frame_of(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> String {
    let text = status(cx, shell).1;
    text.split("  -  ").find_map(|p| p.strip_prefix("frame ")).unwrap_or("").to_owned()
}

#[gpui_kit::test]
fn an_animation_plays_pauses_and_steps_without_touching_the_zoom(cx: &mut TestAppContext) {
    let dir = TempDir::new("anim");
    let file = gif(&dir, "a.gif");
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &file);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    assert_eq!(frame_of(cx, &shell), "1/3");

    press(cx, handle, "ctrl-1");
    let zoom = (factor(cx, &shell), cx.update(|cx| shell.read(cx).pan_offset()));
    pass(cx, 100);
    assert_eq!(frame_of(cx, &shell), "2/3");
    pass(cx, 100);
    pass(cx, 100);
    assert_eq!(frame_of(cx, &shell), "1/3", "it loops");
    assert_eq!((factor(cx, &shell), cx.update(|cx| shell.read(cx).pan_offset())), zoom);

    press(cx, handle, "space");
    pass(cx, 1000);
    assert_eq!(frame_of(cx, &shell), "1/3", "paused");
    press(cx, handle, ",");
    assert_eq!(frame_of(cx, &shell), "3/3");
    press(cx, handle, ".");
    press(cx, handle, ".");
    assert_eq!(frame_of(cx, &shell), "2/3");
    press(cx, handle, "space");
    pass(cx, 100);
    assert_eq!(frame_of(cx, &shell), "3/3", "playing again");
}

#[gpui_kit::test]
fn another_image_or_a_crop_ends_the_animation(cx: &mut TestAppContext) {
    let dir = TempDir::new("anim-end");
    let file = gif(&dir, "a.gif");
    let still = dir.png("b.png", 30, 20);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &file);
    open_path(cx, &shell, &still);
    pass(cx, 500);
    assert_eq!(frame_of(cx, &shell), "");
    press(cx, handle, "space");
    press(cx, handle, ".");
    assert_eq!(frame_of(cx, &shell), "", "frame keys do nothing on a still image");

    open_path(cx, &shell, &file);
    shell.update(cx, |s, cx| s.apply_resize(20, 10, iv_tools::resize::Resample::Nearest, cx));
    cx.run_until_parked();
    pass(cx, 500);
    assert_eq!(frame_of(cx, &shell), "");
    assert!(status(cx, &shell).1.contains("20 x 10"), "{}", status(cx, &shell).1);
}

#[gpui_kit::test]
fn typing_in_the_resize_sheet_does_not_step_frames(cx: &mut TestAppContext) {
    let dir = TempDir::new("anim-sheet");
    let file = gif(&dir, "a.gif");
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &file);
    press(cx, handle, "space");
    press(cx, handle, "ctrl-shift-r");
    press(cx, handle, ".");
    assert_eq!(frame_of(cx, &shell), "1/3");
}

#[gpui_kit::test]
fn opening_a_tool_pauses_so_it_works_on_the_frame_seen(cx: &mut TestAppContext) {
    let dir = TempDir::new("anim-tools");
    let file = gif(&dir, "a.gif");
    for keys in ["ctrl-p", "ctrl-shift-r", "ctrl-shift-x"] {
        let (handle, shell) = open(cx, false);
        open_path(cx, &shell, &file);
        cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
        pass(cx, 100);
        press(cx, handle, keys);
        pass(cx, 500);
        assert_eq!(frame_of(cx, &shell), "2/3", "{keys}");
    }
}

#[gpui_kit::test]
fn space_still_presses_a_focused_button(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    // walk the tab order until Space lands on the crop panel's "Close"
    let closed = (1..=16).any(|tabs| {
        let shell_focus = cx.update(|cx| shell.read(cx).focus_handle());
        cx.update_window(handle, |_, window, cx| shell_focus.focus(window, cx)).unwrap();
        if !cx.update(|cx| shell.read(cx).cropping().is_active()) {
            press(cx, handle, "ctrl-shift-x");
        }
        for _ in 0..tabs {
            press(cx, handle, "tab");
        }
        press(cx, handle, "space");
        !cx.update(|cx| shell.read(cx).cropping().is_active())
    });
    assert!(closed, "Space never activated a button");
}

#[gpui_kit::test]
fn a_crop_drag_that_leaves_the_canvas_reaches_the_image_edge(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-shift-x", cx);
        window.render_frame(cx);
        frame_the_top_left(window, cx);
        // far outside the window, as a fast drag does
        let corner = on_picture(window, 0.5, 0.5);
        window.drag(corner, point(px(2000.), px(2000.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert_eq!((sel.x + sel.w, sel.y + sel.h), (2000, 1000), "{sel:?}");
}

#[gpui_kit::test]
fn crop_and_the_colour_picker_close_each_other(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    let active = |cx: &mut TestAppContext| {
        cx.update(|cx| (shell.read(cx).picking().is_active(), shell.read(cx).cropping().is_active()))
    };
    press(cx, handle, "ctrl-shift-c");
    press(cx, handle, "ctrl-shift-x");
    assert_eq!(active(cx), (false, true));
    press(cx, handle, "ctrl-shift-c");
    assert_eq!(active(cx), (true, false));
}

#[gpui_kit::test]
fn a_drag_that_did_not_start_on_the_image_does_not_redraw_it(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(!cx.update(|cx| shell.read(cx).needs_redraw()));
    cx.update_window(handle, |_, window, cx| {
        // from the status bar, as a slider or text selection would be elsewhere
        let from = window.find("status").bounds().center();
        window.drag(from, from + point(px(60.), px(0.)), cx);
    })
    .unwrap();
    assert!(!cx.update(|cx| shell.read(cx).needs_redraw()));
}

#[gpui_kit::test]
fn the_startup_error_window_shows_the_message_above_its_button(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let long = "cannot write D:/a/very/long/folder\n".repeat(40);
    let window = cx.open_window(size(px(560.), px(400.)), |window, cx| {
        let view = cx.new(|_| iv_shell::StartupError::new(long.clone()));
        assert_eq!(view.read(cx).message(), long);
        Root::new(view, window, cx)
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let text = window.find("startup-error").bounds();
        let button = window.find("startup-error-close").bounds();
        assert!(text.bottom() <= button.top(), "{text:?} {button:?}");
        assert!(button.bottom() <= px(400.), "the button stays inside the window: {button:?}");
    })
    .unwrap();
}

/// A grey HLG PNG (cICP) that declares `max_cll` nits, far from what its pixels hold.
fn hlg_png(w: u32, h: u32, max_cll: u32) -> Vec<u8> {
    fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        let mut crc = !0u32;
        for &byte in &out[4..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
        out
    }
    let mut out = Vec::new();
    image::RgbImage::from_pixel(w, h, image::Rgb([200, 200, 200]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    let mut extra = chunk(b"cICP", &[9, 18, 0, 1]);
    extra.extend(chunk(b"cLLI", &[(max_cll * 10_000).to_be_bytes(), [0; 4]].concat()));
    const AFTER_IHDR: usize = 8 + 25;
    out.splice(AFTER_IHDR..AFTER_IHDR, extra);
    out
}

#[gpui_kit::test]
fn each_file_brings_its_own_reading_of_the_samples(cx: &mut TestAppContext) {
    use iv_hdr::{ToneOptions, Operator, TransferFunction};
    let dir = TempDir::new("hdr");
    let sdr = dir.png("a.png", 20, 10);
    let hdr = dir.0.join("b.png");
    std::fs::write(&hdr, hlg_png(30, 10, 600)).unwrap();
    let (handle, shell) = open(cx, false);
    cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
    let source = |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).tone_source());

    open_path(cx, &shell, &hdr);
    assert_eq!(status(cx, &shell).1, "2 / 2  -  30 x 10", "both files are in the folder");
    assert_eq!(source(cx), Some((TransferFunction::Hlg, 600.0)));
    open_path(cx, &shell, &sdr);
    assert_eq!(source(cx), Some((TransferFunction::Linear, 0.0)));
    open_path(cx, &shell, &hdr);
    assert_eq!(source(cx), Some((TransferFunction::Hlg, 600.0)));

    // a settings change redraws but does not forget what the file said
    shell.update(cx, |s, cx| s.set_tone_options(ToneOptions { operator: Operator::Filmic, ..Default::default() }, cx));
    assert_eq!(source(cx), Some((TransferFunction::Hlg, 600.0)));

    // a crop of an HDR image is still read the same way
    assert!(shell.update(cx, |s, cx| s.enter_edit(cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
    })
    .unwrap();
    shell.update(cx, |s, cx| s.apply_crop(cx));
    assert!(cx.update(|cx| shell.read(cx).edit_status()).unwrap().dirty);
    assert_eq!(source(cx), Some((TransferFunction::Hlg, 600.0)));
}

#[gpui_kit::test]
fn the_window_takes_the_system_theme(cx: &mut TestAppContext) {
    use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};

    let (window, _) = open(cx, false);
    // the test platform is light; start dark to see the system's choice being taken
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
    cx.update_window(window, |_, window, cx| iv_shell::follow_system_theme(window, cx)).unwrap();
    cx.update(|cx| assert!(!cx.theme().is_dark()));
}

fn draw(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn dragging_the_zoom_slider_zooms_and_the_arrow_keys_still_change_images(cx: &mut TestAppContext) {
    let dir = TempDir::new("slider");
    let a = dir.png("a.png", 2000, 1000);
    dir.png("b.png", 20, 10);
    let (handle, shell) = open(cx, false);
    cx.simulate_window_resize(handle, size(px(1000.), px(600.)));
    open_path(cx, &shell, &a);
    draw(cx, handle);
    let fitted = factor(cx, &shell).unwrap();
    cx.update_window(handle, |_, window, cx| {
        let slider = window.find("bottom-slider").bounds();
        let from = slider.center();
        window.drag(from, from + point(slider.size.width * 0.3, px(0.)), cx);
    })
    .unwrap();
    assert!(factor(cx, &shell).unwrap() > fitted.max(1.0), "{:?}", factor(cx, &shell));
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(status(cx, &shell).0, "b.png - ImageViewPlus");
}

#[gpui_kit::test]
fn a_file_shows_its_format_and_size_until_it_is_cropped(cx: &mut TestAppContext) {
    let dir = TempDir::new("fileinfo");
    let a = dir.png("a.png", 200, 100);
    let bytes = std::fs::metadata(&a).unwrap().len();
    let (_, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    let file = cx.update(|cx| shell.read(cx).state().file().cloned()).unwrap();
    assert_eq!((file.format.as_str(), file.bytes), ("PNG", bytes));
    shell.update(cx, |s, cx| s.show_image("a.png (cropped)", image(10, 10), cx));
    assert!(cx.update(|cx| shell.read(cx).state().file().is_none()));
}

#[gpui_kit::test]
fn the_info_panel_replaces_the_other_side_panels(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    draw(cx, handle);
    press(cx, handle, "ctrl-shift-x");
    press(cx, handle, "ctrl-i");
    assert_eq!(
        cx.update(|cx| (shell.read(cx).is_info_open(), shell.read(cx).cropping().is_active())),
        (true, false)
    );
    press(cx, handle, "ctrl-shift-c");
    assert_eq!(
        cx.update(|cx| (shell.read(cx).is_info_open(), shell.read(cx).picking().is_active())),
        (false, true)
    );
    press(cx, handle, "ctrl-i");
    assert!(!cx.update(|cx| shell.read(cx).picking().is_active()));
}

#[gpui_kit::test]
fn full_screen_drops_the_title_bar_and_escape_brings_it_back(cx: &mut TestAppContext) {
    let (handle, _) = open(cx, true);
    let has_toolbar = |cx: &mut TestAppContext| {
        draw(cx, handle);
        cx.update_window(handle, |_, window, _| {
            (window.is_fullscreen(), window.try_find("toolbar").is_some())
        })
        .unwrap()
    };
    assert_eq!(has_toolbar(cx), (false, true));
    press(cx, handle, "f11");
    assert_eq!(has_toolbar(cx), (true, false));
    press(cx, handle, "escape");
    assert_eq!(has_toolbar(cx), (false, true));
}

#[gpui_kit::test]
fn the_smallest_window_keeps_the_zoom_controls_inside_and_cuts_a_long_error(cx: &mut TestAppContext) {
    let dir = TempDir::new("narrowbar");
    let good = dir.png("a.png", 2000, 1000);
    let bad = dir.0.join(format!("{}.png", "very-long-name-".repeat(8)));
    std::fs::write(&bad, b"not a png").unwrap();
    let (handle, shell) = open(cx, false);
    cx.simulate_window_resize(handle, size(px(400.), px(300.)));
    open_path(cx, &shell, &good);
    open_path(cx, &shell, &bad);
    draw(cx, handle);
    cx.update_window(handle, |_, window, _| {
        for id in ["bottom-info", "bottom-zoom-level", "bottom-zoom-in", "bottom-full-screen"] {
            let b = window.find(id).bounds();
            assert!(b.left() >= px(0.) && b.right() <= px(400.), "{id}: {b:?}");
        }
        assert!(window.find("status-text").bounds().right() <= window.find("bottom-info").bounds().left());
        assert!(window.try_find("bottom-slider").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_notice_is_shown_whole_at_the_default_width(cx: &mut TestAppContext) {
    let dir = TempDir::new("notice");
    let a = dir.png("a.png", 2000, 1000);
    let (handle, shell) = open(cx, false);
    cx.simulate_window_resize(handle, size(px(1100.), px(750.)));
    open_path(cx, &shell, &a);
    press(cx, handle, "ctrl-shift-e");
    draw(cx, handle);
    cx.update_window(handle, |_, window, _| {
        let message = window.find("status-message").bounds();
        let text = window.find("status-text").bounds();
        assert!(message.right() <= text.right(), "{message:?} in {text:?}");
    })
    .unwrap();
}

fn three(dir: &TempDir) -> [PathBuf; 3] {
    [dir.png("a.png", 10, 10), dir.png("b.png", 20, 10), dir.png("c.png", 30, 10)]
}

fn title(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> String {
    status(cx, shell).0.trim_end_matches(" - ImageViewPlus").to_owned()
}

/// Draw, so the strip asks for its thumbnails, and let the workers finish.
fn draw_strip(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
    for _ in 0..3 {
        draw(cx, handle);
        settle(cx);
    }
}

fn shows(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(handle, |_, window, _| window.try_find(id).is_some()).unwrap()
}

#[gpui_kit::test]
fn the_filmstrip_shows_the_folder_and_a_click_opens_a_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("strip");
    let [a, _, c] = three(&dir);
    std::fs::write(dir.0.join("d.png"), b"not a png").unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    assert!(!shows(cx, handle, "filmstrip"), "closed until asked for");
    press(cx, handle, "ctrl-t");
    draw_strip(cx, handle);
    assert!(shows(cx, handle, "thumbnail-c.png"));
    let strip = cx.update(|cx| shell.read(cx).filmstrip().clone());
    strip.update(cx, |s, _| {
        assert!(s.has_thumbnail(&a) && s.has_thumbnail(&c));
        assert!(!s.has_thumbnail(&dir.0.join("d.png")), "a broken file has a blank cell");
    });
    cx.update_window(handle, |_, window, cx| window.click("thumbnail-c.png", cx)).unwrap();
    settle(cx);
    assert_eq!(title(cx, &shell), "c.png");
    assert_eq!(status(cx, &shell).1.split("  -  ").next(), Some("3 / 4"));
    // the keys still reach the viewer after the click
    press(cx, handle, "left");
    settle(cx);
    assert_eq!(title(cx, &shell), "b.png");
    press(cx, handle, "ctrl-t");
    draw(cx, handle);
    assert!(!shows(cx, handle, "filmstrip"));
}

#[gpui_kit::test]
fn a_deleted_file_leaves_the_filmstrip(cx: &mut TestAppContext) {
    let dir = TempDir::new("strip-delete");
    let [a, _, _] = three(&dir);
    let (handle, _, _) = viewer_with_trash(cx, &a, false);
    press(cx, handle, "ctrl-t");
    draw_strip(cx, handle);
    press_delete(cx, handle, true);
    draw_strip(cx, handle);
    assert!(!shows(cx, handle, "thumbnail-a.png"));
    assert!(shows(cx, handle, "thumbnail-b.png"));
}

#[gpui_kit::test]
fn descending_order_numbers_the_file_by_its_place_in_that_order(cx: &mut TestAppContext) {
    let dir = TempDir::new("desc-position");
    let [a, _, _] = three(&dir);
    let (_, shell) = open(cx, false);
    shell.update(cx, |s, cx| {
        let mut config = s.config().clone();
        config.sort_descending = true;
        s.apply_config(&config, cx);
    });
    open_path(cx, &shell, &a);
    assert_eq!(status(cx, &shell).1.split("  -  ").next(), Some("3 / 3"));
}

#[gpui_kit::test]
fn the_slideshow_runs_in_full_screen_skips_a_broken_file_and_escape_ends_it(cx: &mut TestAppContext) {
    let dir = TempDir::new("show");
    let a = dir.png("a.png", 10, 10);
    std::fs::write(dir.0.join("b.png"), b"not a png").unwrap();
    dir.png("c.png", 30, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    let full_screen = |cx: &mut TestAppContext| cx.update_window(handle, |_, window, _| window.is_fullscreen()).unwrap();
    press(cx, handle, "f5");
    assert!(full_screen(cx));
    let slide = iv_shell::SLIDE_TIME.as_millis() as u64;
    pass(cx, slide - 100);
    assert_eq!(title(cx, &shell), "a.png", "not before its time");
    pass(cx, 100);
    settle(cx);
    assert_eq!(title(cx, &shell), "c.png", "the broken file is passed over");
    pass(cx, slide);
    settle(cx);
    assert_eq!(title(cx, &shell), "a.png", "and it goes round");
    draw(cx, handle);
    press(cx, handle, "escape");
    settle(cx);
    assert!(!full_screen(cx));
    assert!(!cx.update(|cx| shell.read(cx).is_slideshow()));
    pass(cx, slide * 2);
    assert_eq!(title(cx, &shell), "a.png");
}

#[gpui_kit::test]
fn a_tool_ends_the_slideshow_and_full_screen_by_hand_does_too(cx: &mut TestAppContext) {
    let dir = TempDir::new("show-stop");
    let [a, _, _] = three(&dir);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    for key in ["ctrl-shift-x", "f11", "f5"] {
        draw(cx, handle);
        press(cx, handle, "f5");
        assert!(cx.update(|cx| shell.read(cx).is_slideshow()), "{key}");
        draw(cx, handle);
        press(cx, handle, key);
        settle(cx);
        draw(cx, handle);
        assert!(!cx.update(|cx| shell.read(cx).is_slideshow()), "{key}");
        assert!(!cx.update_window(handle, |_, window, _| window.is_fullscreen()).unwrap(), "{key}");
    }
    pass(cx, iv_shell::SLIDE_TIME.as_millis() as u64 * 2);
    assert_eq!(title(cx, &shell), "a.png");
}

#[gpui_kit::test]
fn a_folder_with_nothing_else_to_show_has_no_slideshow(cx: &mut TestAppContext) {
    let dir = TempDir::new("show-one");
    let a = dir.png("a.png", 10, 10);
    let bad = dir.0.join("b.png");
    std::fs::write(&bad, b"not a png").unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    // the only other file is broken: one round, then it gives up
    std::fs::remove_file(&a).unwrap();
    press(cx, handle, "f5");
    for _ in 0..3 {
        pass(cx, iv_shell::SLIDE_TIME.as_millis() as u64);
        settle(cx);
    }
    assert!(!cx.update(|cx| shell.read(cx).is_slideshow()));
    assert_eq!(title(cx, &shell), "a.png");
}

#[gpui_kit::test]
fn the_mouse_wheel_moves_the_filmstrip_sideways(cx: &mut TestAppContext) {
    let dir = TempDir::new("strip-wheel");
    let first = dir.png("f00.png", 10, 10);
    for i in 1..30 {
        dir.png(&format!("f{i:02}.png"), 10, 10);
    }
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &first);
    press(cx, handle, "ctrl-t");
    draw_strip(cx, handle);
    assert!(!shows(cx, handle, "thumbnail-f29.png"));
    cx.update_window(handle, |_, window, cx| {
        window.scroll("filmstrip", ScrollDelta::Pixels(point(px(0.), px(-5000.))), cx);
    })
    .unwrap();
    draw_strip(cx, handle);
    assert!(shows(cx, handle, "thumbnail-f29.png"));
    assert_eq!(title(cx, &shell), "f00.png", "scrolling does not open anything");
}

// ---- edit mode ----

#[gpui_kit::test]
fn the_keys_still_work_after_leaving_edit_mode_with_its_buttons(cx: &mut TestAppContext) {
    let dir = TempDir::new("edit-focus");
    let a = dir.png("a.png", 200, 100);
    dir.png("b.png", 20, 10);
    for (dirty, tabs) in [(false, false), (true, false), (false, true)] {
        let (handle, shell) = open(cx, false);
        open_path(cx, &shell, &a);
        click(cx, handle, "toolbar-edit");
        if dirty {
            resize_to(cx, &shell, 50, 40);
            click(cx, handle, "edit-compare");
            click(cx, handle, "edit-revert");
            click(cx, handle, "edit-undo");
            click(cx, handle, "edit-back");
            click(cx, handle, "ok");
        } else if tabs {
            press(cx, handle, "tab");
            press(cx, handle, "space");
        } else {
            click(cx, handle, "edit-back");
        }
        assert_eq!(edit_status(cx, &shell), None, "dirty {dirty}, tabs {tabs}");
        press(cx, handle, "right");
        settle(cx);
        assert_eq!(status(cx, &shell).0, "b.png - ImageViewPlus", "dirty {dirty}, tabs {tabs}");
    }
}

fn edit_status(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> Option<iv_shell::EditStatus> {
    cx.update(|cx| shell.read(cx).edit_status())
}

fn image_size(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> Option<(u32, u32)> {
    cx.update(|cx| shell.read(cx).state().size())
}

fn resize_to(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, w: u32, h: u32) {
    shell.update(cx, |s, cx| s.apply_resize(w, h, iv_tools::resize::Resample::Nearest, cx));
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_edit_can_be_undone_redone_and_reverted(cx: &mut TestAppContext) {
    let dir = TempDir::new("edit-history");
    let a = dir.png("a.png", 200, 100);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    resize_to(cx, &shell, 50, 40);
    assert_eq!(image_size(cx, &shell), Some((50, 40)));
    let s = edit_status(cx, &shell).expect("an edit opens edit mode");
    assert!(s.changed && s.dirty && s.can_undo && !s.can_redo);

    press(cx, handle, "ctrl-z");
    assert_eq!(image_size(cx, &shell), Some((200, 100)));
    assert!(cx.update(|cx| shell.read(cx).state().file().is_some()), "the original is the file again");
    assert!(!edit_status(cx, &shell).unwrap().dirty);
    press(cx, handle, "ctrl-y");
    assert_eq!(image_size(cx, &shell), Some((50, 40)));

    click(cx, handle, "edit-revert");
    assert_eq!(image_size(cx, &shell), Some((200, 100)));
    click(cx, handle, "edit-undo");
    assert_eq!(image_size(cx, &shell), Some((50, 40)));
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(dir.png("same.png", 200, 100)).unwrap(), "the disk is untouched");
}

#[gpui_kit::test]
fn compare_leaves_the_edited_image_as_it_is(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    resize_to(cx, &shell, 50, 40);
    assert!(!edit_status(cx, &shell).unwrap().comparing);
    click(cx, handle, "edit-compare");
    assert!(edit_status(cx, &shell).unwrap().comparing);
    assert_eq!(image_size(cx, &shell), Some((50, 40)));
    press(cx, handle, "ctrl-z");
    assert!(!edit_status(cx, &shell).unwrap().comparing, "any step ends the comparison");
}

#[gpui_kit::test]
fn leaving_with_unsaved_changes_asks_first(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    resize_to(cx, &shell, 50, 40);
    click(cx, handle, "edit-back");
    assert!(edit_status(cx, &shell).is_some(), "asking");
    press(cx, handle, "escape");
    assert_eq!(image_size(cx, &shell), Some((50, 40)), "keep editing");

    click(cx, handle, "edit-back");
    click(cx, handle, "ok");
    assert_eq!(edit_status(cx, &shell), None);
    assert_eq!(image_size(cx, &shell), Some((2000, 1000)), "discarded");
}

#[gpui_kit::test]
fn escape_leaves_an_unchanged_edit_at_once(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    click(cx, handle, "toolbar-edit");
    assert!(edit_status(cx, &shell).is_some());
    press(cx, handle, "escape");
    assert_eq!(edit_status(cx, &shell), None);
    assert!(!cx.update(|cx| shell.read(cx).cropping().is_active()));
}

#[gpui_kit::test]
fn the_next_image_key_does_not_throw_an_edit_away(cx: &mut TestAppContext) {
    let dir = TempDir::new("edit-next");
    let a = dir.png("a.png", 200, 100);
    dir.png("b.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    resize_to(cx, &shell, 50, 40);
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(status(cx, &shell).0, "a.png - ImageViewPlus");
    press(cx, handle, "escape"); // keep editing
    for key in ["delete", "f5", "ctrl-t"] {
        press(cx, handle, key);
        press(cx, handle, "escape");
    }
    assert!(a.exists());
}

#[gpui_kit::test]
fn an_animation_comes_back_when_the_edit_is_undone_or_left(cx: &mut TestAppContext) {
    let dir = TempDir::new("edit-anim");
    let file = gif(&dir, "a.gif");
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &file);
    pass(cx, 100);
    resize_to(cx, &shell, 20, 10);
    assert_eq!(frame_of(cx, &shell), "");
    press(cx, handle, "ctrl-z");
    assert!(frame_of(cx, &shell).ends_with("/3"), "{}", frame_of(cx, &shell));
    press(cx, handle, "ctrl-y");
    assert_eq!(frame_of(cx, &shell), "");
    shell.update(cx, |s, cx| s.apply_resize(30, 30, iv_tools::resize::Resample::Nearest, cx));
    cx.run_until_parked();
    click(cx, handle, "edit-back");
    click(cx, handle, "ok");
    let before = frame_of(cx, &shell);
    pass(cx, 500);
    assert!(before.ends_with("/3") && frame_of(cx, &shell) != before, "it plays again: {before}");
}

// ---- Save over the original ----

/// Ctrl+S, and let the file be checked so the dialog is up.
fn save_over(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
    draw(cx, handle);
    press(cx, handle, "ctrl-s");
    settle(cx);
    draw(cx, handle);
}

fn dialog_open(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) -> bool {
    cx.update_window(handle, |_, window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap()
}

/// Accept what "Save as" offers (format and quality), so the system's file dialog is asked next.
fn choose_file(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
    draw(cx, handle);
    click(cx, handle, "ok");
    settle(cx);
}

/// Call `save_image` as the menu does, after `before`.
fn save_after(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, shell: &Entity<ViewerShell>, before: impl FnOnce(&mut ViewerShell, &mut gpui_kit::Context<ViewerShell>)) {
    cx.update_window(handle, |_, window, cx| {
        shell.update(cx, |s, cx| {
            before(s, cx);
            s.save_image(window, cx);
        })
    })
    .unwrap();
}

fn pixels_of(path: &Path) -> (u32, u32) {
    image::image_dimensions(path).unwrap()
}

#[gpui_kit::test]
fn save_asks_then_writes_over_the_file_and_makes_its_thumbnail_again(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-over");
    let a = dir.png("a.png", 200, 100);
    dir.png("b.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    press(cx, handle, "ctrl-t");
    draw_strip(cx, handle);
    let strip = cx.update(|cx| shell.read(cx).filmstrip().clone());
    assert_eq!(strip.update(cx, |s, _| s.thumbnail_size(&a)), Some((128, 64)));
    resize_to(cx, &shell, 50, 40);
    let before = std::fs::read(&a).unwrap();

    save_over(cx, handle);
    assert!(dialog_open(cx, handle), "asking first");
    press(cx, handle, "escape");
    assert_eq!(std::fs::read(&a).unwrap(), before, "cancelled: not written");
    assert!(edit_status(cx, &shell).unwrap().dirty);

    save_over(cx, handle);
    click(cx, handle, "ok");
    settle(cx);
    assert_eq!(pixels_of(&a), (50, 40));
    assert_eq!(edit_status(cx, &shell), None, "back to viewing the saved file");
    assert_eq!(image_size(cx, &shell), Some((50, 40)));
    assert_eq!(status(cx, &shell).0, "a.png - ImageViewPlus");
    draw_strip(cx, handle);
    assert_eq!(strip.update(cx, |s, _| s.thumbnail_size(&a)), Some((50, 40)), "made again from the new file");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "no temporary file is left");
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(status(cx, &shell).0, "b.png - ImageViewPlus", "the keys still work");
}

#[gpui_kit::test]
fn save_keeps_a_file_it_would_damage_and_offers_save_as(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-refused");
    let deep = dir.0.join("deep.png");
    image::ImageBuffer::<image::Rgb<u16>, _>::from_pixel(60, 30, image::Rgb([1000, 2, 3])).save(&deep).unwrap();
    let before = std::fs::read(&deep).unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &deep);
    resize_to(cx, &shell, 50, 40);

    save_over(cx, handle);
    assert!(dialog_open(cx, handle));
    click(cx, handle, "ok"); // "Save as…"
    settle(cx);
    assert!(dialog_open(cx, handle), "the format is asked, not dismissed with the refusal");
    choose_file(cx, handle);
    assert!(cx.did_prompt_for_new_path());
    let copy = dir.0.join("copy.jpg");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(cx);
    assert_eq!(std::fs::read(&deep).unwrap(), before);
    assert!(std::fs::read(&copy).unwrap().starts_with(&[0xFF, 0xD8]), "the name asked for JPEG");
    assert_eq!(status(cx, &shell).0, "copy.jpg - ImageViewPlus");
}

#[gpui_kit::test]
fn a_failed_save_leaves_the_file_and_the_edit(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-locked");
    let a = dir.png("a.png", 200, 100);
    let before = std::fs::read(&a).unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    resize_to(cx, &shell, 50, 40);
    let mut locked = std::fs::metadata(&a).unwrap().permissions();
    locked.set_readonly(true);
    std::fs::set_permissions(&a, locked.clone()).unwrap();

    save_over(cx, handle);
    click(cx, handle, "ok");
    settle(cx);
    assert_eq!(std::fs::read(&a).unwrap(), before);
    assert!(status(cx, &shell).1.contains("Cannot save: the file is read-only"), "{:?}", status(cx, &shell));
    assert!(edit_status(cx, &shell).unwrap().dirty);

    #[allow(clippy::permissions_set_readonly_false)]
    locked.set_readonly(false);
    std::fs::set_permissions(&a, locked).unwrap();
}

#[gpui_kit::test]
fn save_as_refuses_a_name_it_cannot_write(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-name");
    let a = dir.png("a.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    // outside edit mode there is nothing to save over: Ctrl+S asks for a name
    press(cx, handle, "ctrl-s");
    assert!(!cx.did_prompt_for_new_path(), "the format comes first");
    choose_file(cx, handle);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(dir.0.join("a.gif")));
    settle(cx);
    assert!(!dir.0.join("a.gif").exists());
    assert!(status(cx, &shell).1.contains("use a name ending"), "{:?}", status(cx, &shell));
}

#[gpui_kit::test]
fn save_as_writes_the_chosen_format_and_quality(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-format");
    let a = dir.0.join("a.png");
    image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([(x * 37) as u8, (y * 53) as u8, (x * y) as u8])).save(&a).unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    let mut save_as = |name: &str, format: &'static str, quality: Option<&'static str>| {
        let path = dir.0.join(name);
        press(cx, handle, "ctrl-shift-s");
        click(cx, handle, format);
        if let Some(quality) = quality {
            click(cx, handle, quality);
        }
        choose_file(cx, handle);
        let chosen = path.clone();
        cx.simulate_new_path_selection(move |_| Some(chosen.clone()));
        settle(cx);
        // the saved file is now the shown one only if it has the shown name, which it never has
        path
    };
    let low = save_as("low.jpg", "save-jpeg", Some("quality-60"));
    let best = save_as("best.jpg", "save-jpeg", Some("quality-100"));
    let length = |path: &Path| std::fs::metadata(path).unwrap().len();
    assert!(length(&low) < length(&best), "{} {}", length(&low), length(&best));
    // no extension: the chosen format gives it
    save_as("plain", "save-webp", None);
    assert!(std::fs::read(dir.0.join("plain.webp")).unwrap().starts_with(b"RIFF"));
    // a typed extension wins over the choice
    save_as("typed.png", "save-jpeg", None);
    assert!(std::fs::read(dir.0.join("typed.png")).unwrap().starts_with(b"\x89PNG"));
}

#[gpui_kit::test]
fn enter_takes_what_save_as_offers(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-enter");
    let a = dir.png("a.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    press(cx, handle, "ctrl-shift-s");
    settle(cx);
    draw(cx, handle);
    press(cx, handle, "enter");
    settle(cx);
    assert!(cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn enter_still_confirms_after_picking_with_the_mouse(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-enter-click");
    let a = dir.png("a.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    press(cx, handle, "ctrl-shift-s");
    settle(cx);
    click(cx, handle, "save-jpeg");
    click(cx, handle, "quality-60");
    draw(cx, handle);
    press(cx, handle, "enter");
    settle(cx);
    assert!(cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn save_as_onto_the_source_loses_nothing_either(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-as-self");
    let deep = dir.0.join("deep.png");
    image::ImageBuffer::<image::Rgb<u16>, _>::from_pixel(60, 30, image::Rgb([1000, 2, 3])).save(&deep).unwrap();
    let before = std::fs::read(&deep).unwrap();
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &deep);
    draw(cx, handle);
    press(cx, handle, "ctrl-s");
    choose_file(cx, handle);
    cx.simulate_new_path_selection(|_| Some(deep.clone()));
    settle(cx);
    assert_eq!(std::fs::read(&deep).unwrap(), before);
    assert!(status(cx, &shell).1.contains("8 bits"), "{:?}", status(cx, &shell));
}

#[gpui_kit::test]
fn save_takes_the_frame_that_was_not_applied_yet(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-framed");
    let a = dir.png("a.png", 200, 100);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    press(cx, handle, "ctrl-shift-x");

    save_over(cx, handle);
    assert!(!dialog_open(cx, handle), "the whole picture is framed: nothing to save");

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
    })
    .unwrap();
    save_over(cx, handle);
    assert!(dialog_open(cx, handle));
    click(cx, handle, "ok");
    settle(cx);
    assert_eq!(pixels_of(&a), (100, 100));
}

#[gpui_kit::test]
fn save_as_takes_the_frame_that_was_not_applied_yet(cx: &mut TestAppContext) {
    let dir = TempDir::new("save-as-framed");
    let a = dir.png("a.png", 200, 100);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    press(cx, handle, "ctrl-shift-x");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
    })
    .unwrap();
    press(cx, handle, "ctrl-shift-s");
    choose_file(cx, handle);
    let copy = dir.0.join("copy.png");
    let chosen = copy.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen.clone()));
    settle(cx);
    assert_eq!(pixels_of(&copy), (100, 100));
    assert_eq!(pixels_of(&a), (200, 100), "the original is left alone");
}

/// Edit mode on a 2000 x 1000 picture, drawn once.
fn straighten_window(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let (handle, shell) = open(cx, true);
    press(cx, handle, "ctrl-shift-x");
    (handle, shell)
}

fn size_of(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> (u32, u32) {
    cx.update(|cx| shell.read(cx).state().size()).unwrap()
}

/// What the slider does: move to `degrees` and let go.
fn straighten_to(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, degrees: f32) {
    shell.update(cx, |s, cx| {
        s.preview_straighten(degrees, cx);
        s.apply_straighten(cx);
    });
    settle(cx);
}

fn full(degrees: f32) -> (u32, u32) {
    iv_tools::straighten::straightened_size((2000, 1000), degrees)
}

#[gpui_kit::test]
fn one_drag_of_the_straighten_slider_is_one_step(cx: &mut TestAppContext) {
    let (handle, shell) = straighten_window(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let track = window.find("straighten-slider").bounds();
        let to = track.center() + point(track.size.width * 0.25, px(0.));
        window.drag(track.center(), to, cx);
        window.render_frame(cx);
    })
    .unwrap();
    settle(cx);
    let angle = cx.update(|cx| shell.read(cx).straighten_angle());
    assert!(angle > 10.0, "{angle}");
    assert_eq!(size_of(cx, &shell), full(angle));
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(size_of(cx, &shell), (2000, 1000));
    assert!(!cx.update(|cx| shell.read(cx).edit_status()).unwrap().can_undo, "one step only");
    assert_eq!(cx.update(|cx| shell.read(cx).straighten_angle()), 0.0);
}

#[gpui_kit::test]
fn a_preview_changes_nothing_until_it_is_let_go(cx: &mut TestAppContext) {
    let (_handle, shell) = straighten_window(cx);
    shell.update(cx, |s, cx| s.preview_straighten(10.0, cx));
    assert_eq!(size_of(cx, &shell), (2000, 1000));
    assert!(!cx.update(|cx| shell.read(cx).edit_status()).unwrap().dirty);
    // back where it was: no step
    straighten_to(cx, &shell, 0.0);
    assert!(!cx.update(|cx| shell.read(cx).edit_status()).unwrap().can_undo);
}

#[gpui_kit::test]
fn every_angle_is_taken_from_the_same_picture(cx: &mut TestAppContext) {
    let (_handle, shell) = straighten_window(cx);
    straighten_to(cx, &shell, 10.0);
    straighten_to(cx, &shell, 15.0);
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(cx.update(|cx| shell.read(cx).straighten_angle()), 10.0);
    straighten_to(cx, &shell, 20.0);
    assert_eq!(size_of(cx, &shell), full(20.0), "not cut again from the 10 degree picture");
    straighten_to(cx, &shell, 0.0);
    assert_eq!(size_of(cx, &shell), (2000, 1000));
}

#[gpui_kit::test]
fn nothing_acts_on_the_picture_while_it_is_being_straightened(cx: &mut TestAppContext) {
    let (handle, shell) = straighten_window(cx);
    save_after(cx, handle, &shell, |s, cx| {
        s.preview_straighten(10.0, cx);
        s.apply_straighten(cx);
        s.turn(Transform::RotateRight, cx);
    });
    assert!(!dialog_open(cx, handle), "the old pixels must not be saved");
    assert!(status(cx, &shell).1.contains("Still applying"));
    settle(cx);
    assert_eq!(size_of(cx, &shell), full(10.0));
    press(cx, handle, "ctrl-shift-s");
    choose_file(cx, handle);
    assert!(cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn leaving_edit_mode_drops_a_preview_and_the_keys_keep_working(cx: &mut TestAppContext) {
    let (handle, shell) = straighten_window(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("straighten-slider", cx);
        window.render_frame(cx);
    })
    .unwrap();
    shell.update(cx, |s, cx| s.preview_straighten(30.0, cx));
    click(cx, handle, "edit-back");
    settle(cx);
    assert!(cx.update(|cx| shell.read(cx).edit_status()).is_none());
    assert_eq!(size_of(cx, &shell), (2000, 1000));
    press(cx, handle, "ctrl-shift-x");
    assert!(cx.update(|cx| shell.read(cx).edit_status()).is_some(), "the hotkey still arrives");
    assert_eq!(cx.update(|cx| shell.read(cx).straighten_angle()), 0.0);
}

#[gpui_kit::test]
fn straightening_scales_a_chosen_frame_and_leaves_a_whole_one_alone(cx: &mut TestAppContext) {
    let (handle, shell) = straighten_window(cx);
    straighten_to(cx, &shell, 10.0);
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert_eq!((sel.w as u32, sel.h as u32), full(10.0));
    assert!(!cx.update(|cx| shell.read(cx).cropping().has_pending()));

    straighten_to(cx, &shell, 0.0);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
    })
    .unwrap();
    straighten_to(cx, &shell, 20.0);
    let sel = cx.update(|cx| shell.read(cx).cropping().selection());
    assert!((sel.w - sel.h).abs() <= 2, "{sel:?}");
    assert!((sel.h - full(20.0).1 as i32).abs() <= 2, "{sel:?}");
    assert!(cx.update(|cx| shell.read(cx).cropping().has_pending()));
}

#[gpui_kit::test]
fn a_slider_reached_with_tab_takes_the_arrow_keys(cx: &mut TestAppContext) {
    let (handle, shell) = straighten_window(cx);
    let angle = |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).straighten_angle());
    // Tab's own walk, until the slider has the focus
    let reached = (0..16).any(|_| {
        cx.update_window(handle, |_, window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
            window.context_stack().iter().any(|c| c.contains("ViewerSlider"))
        })
        .unwrap()
    });
    assert!(reached, "Tab never reached the straighten slider");
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(angle(cx), 1.0);
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(angle(cx), 2.0);
    assert_eq!(size_of(cx, &shell), full(2.0), "each key press is applied");
}

// ---- Enhance ----

fn enhance_window(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    enhance_on(cx, image(2000, 1000))
}

/// The Enhance tab over `picture`.
fn enhance_on(cx: &mut TestAppContext, picture: Arc<PixelBuffer>) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let (handle, shell) = open(cx, true);
    shell.update(cx, |s, cx| s.show_image("b.png", picture, cx));
    press(cx, handle, "ctrl-shift-x");
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Enhance, cx));
    draw(cx, handle);
    (handle, shell)
}

/// What a slider does: move to `value` and let go.
fn adjust_to(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, which: Adjustment, value: f32) {
    shell.update(cx, |s, cx| {
        s.preview_adjustment(which, value, cx);
        s.apply_enhance(cx);
    });
    settle(cx);
}

fn value_of(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, which: Adjustment) -> f32 {
    cx.update(|cx| shell.read(cx).adjustments().get(which))
}

fn steps(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> iv_shell::EditStatus {
    cx.update(|cx| shell.read(cx).edit_status()).unwrap()
}

#[gpui_kit::test]
fn one_drag_of_an_enhance_slider_is_one_step(cx: &mut TestAppContext) {
    let (handle, shell) = enhance_window(cx);
    cx.update_window(handle, |_, window, cx| {
        let row = window.find("adjust-saturation").bounds();
        // the slider is the lower part of the row
        let from = point(row.center().x, row.bottom() - px(8.));
        window.drag(from, from + point(row.size.width * 0.25, px(0.)), cx);
        window.render_frame(cx);
    })
    .unwrap();
    settle(cx);
    let value = value_of(cx, &shell, Adjustment::Saturation);
    assert!(value > 20.0, "{value}");
    assert!(steps(cx, &shell).dirty);
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!steps(cx, &shell).can_undo, "one step only");
    assert_eq!(value_of(cx, &shell, Adjustment::Saturation), 0.0);
}

#[gpui_kit::test]
fn a_slider_moved_before_the_last_one_is_done_keeps_both(cx: &mut TestAppContext) {
    let (_handle, shell) = enhance_window(cx);
    shell.update(cx, |s, cx| {
        s.preview_adjustment(Adjustment::Saturation, 40.0, cx);
        s.apply_enhance(cx);
        s.preview_adjustment(Adjustment::Warmth, 30.0, cx);
        s.apply_enhance(cx);
    });
    settle(cx);
    assert_eq!(value_of(cx, &shell, Adjustment::Saturation), 40.0);
    assert_eq!(value_of(cx, &shell, Adjustment::Warmth), 30.0);
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!steps(cx, &shell).can_undo);
}

#[gpui_kit::test]
fn zoom_stays_through_an_adjustment_and_compare(cx: &mut TestAppContext) {
    for size in [(2000, 1000), (3000, 2000)] {
        let (handle, shell) = enhance_on(cx, image(size.0, size.1));
        press(cx, handle, "ctrl-1");
        draw(cx, handle);
        assert_eq!(factor(cx, &shell), Some(1.0));
        adjust_to(cx, &shell, Adjustment::Brightness, 25.0);
        draw(cx, handle);
        assert_eq!(factor(cx, &shell), Some(1.0), "{size:?} after the change");
        shell.update(cx, |s, cx| s.toggle_compare(cx));
        draw(cx, handle);
        assert_eq!(factor(cx, &shell), Some(1.0), "{size:?} comparing");
        shell.update(cx, |s, cx| {
            s.toggle_compare(cx);
            s.undo(cx);
        });
        draw(cx, handle);
        assert_eq!(factor(cx, &shell), Some(1.0), "{size:?} undone");
    }
}

#[gpui_kit::test]
fn a_chosen_crop_is_applied_on_leaving_the_crop_tab(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    press(cx, handle, "ctrl-shift-x");
    draw(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.click("crop-aspect-Square", cx);
        window.render_frame(cx);
        window.click("edit-tab-enhance", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(size_of(cx, &shell), (1000, 1000));
    assert_eq!(cx.update(|cx| shell.read(cx).edit_tab()), Some(EditTab::Enhance));
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Crop, cx));
    draw(cx, handle);
    assert_eq!(size_of(cx, &shell), (1000, 1000));
}

#[gpui_kit::test]
fn nothing_saves_an_adjustment_that_is_only_previewed(cx: &mut TestAppContext) {
    let (handle, shell) = enhance_window(cx);
    save_after(cx, handle, &shell, |s, cx| s.preview_adjustment(Adjustment::Contrast, 50.0, cx));
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Crop, cx));
    assert!(!dialog_open(cx, handle));
    assert!(status(cx, &shell).1.contains("Still applying"));
    assert_eq!(cx.update(|cx| shell.read(cx).edit_tab()), Some(EditTab::Enhance));
    assert!(!steps(cx, &shell).dirty);
}

#[gpui_kit::test]
fn auto_enhance_is_one_step_and_twice_changes_nothing(cx: &mut TestAppContext) {
    let click = |cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("auto-enhance", cx);
        })
        .unwrap();
        settle(cx);
    };
    // one flat colour has nothing to improve
    let (handle, shell) = enhance_window(cx);
    click(cx, handle);
    assert!(!steps(cx, &shell).can_undo);
    let dull = (0..200 * 100).flat_map(|i| [80 + (i % 50) as u8, 70 + (i % 50) as u8, 60 + (i % 50) as u8, 255]);
    let dull = PixelBuffer::new(200, 100, PixelFormat::Rgba8, dull.collect()).unwrap();
    let (handle, shell) = enhance_on(cx, Arc::new(dull));
    click(cx, handle);
    assert!(steps(cx, &shell).dirty);
    assert!(value_of(cx, &shell, Adjustment::Contrast) > 0.0);
    click(cx, handle);
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!steps(cx, &shell).can_undo, "one step only");
}

// ---- Stylize ----

/// A grey ramp with some colour, so that every filter changes it.
fn colourful() -> Arc<PixelBuffer> {
    let data = (0..600u32 * 400).flat_map(|i| [(i % 600 * 255 / 599) as u8, (i / 600 * 255 / 399) as u8, 90, 255]).collect();
    Arc::new(PixelBuffer::new(600, 400, PixelFormat::Rgba8, data).unwrap())
}

/// The Stylize tab over a colourful picture.
fn stylize_window(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let (handle, shell) = open(cx, true);
    shell.update(cx, |s, cx| s.show_image("b.png", colourful(), cx));
    press(cx, handle, "ctrl-shift-x");
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Stylize, cx));
    draw(cx, handle);
    settle(cx);
    draw(cx, handle);
    (handle, shell)
}

fn filter_of(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> Filter {
    cx.update(|cx| shell.read(cx).filter())
}

fn shown_of(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> Vec<u8> {
    cx.update(|cx| shell.read(cx).picture().unwrap().data().to_vec())
}

#[gpui_kit::test]
fn a_filter_is_one_step_and_replaces_the_one_before(cx: &mut TestAppContext) {
    let (handle, shell) = stylize_window(cx);
    assert!(cx.update(|cx| shell.read(cx).has_filter_tiles()));
    click(cx, handle, "filter-Crisp");
    assert_eq!(filter_of(cx, &shell), Filter::Crisp);
    click(cx, handle, "filter-Amber");
    assert_eq!(filter_of(cx, &shell), Filter::Amber);
    let want = stylize(&colourful(), Filter::Amber).unwrap();
    assert_eq!(shown_of(cx, &shell), want.data(), "measured on the original, not on Crisp");
    // again: nothing new to undo
    click(cx, handle, "filter-Amber");
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(filter_of(cx, &shell), Filter::Crisp);
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(filter_of(cx, &shell), Filter::Original);
    assert!(!steps(cx, &shell).can_undo, "two steps only");
    shell.update(cx, |s, cx| s.redo(cx));
    assert_eq!(filter_of(cx, &shell), Filter::Crisp);
    click(cx, handle, "filter-Original");
    assert_eq!(shown_of(cx, &shell), colourful().data());
}

#[gpui_kit::test]
fn the_last_of_two_quick_choices_wins(cx: &mut TestAppContext) {
    let (_handle, shell) = stylize_window(cx);
    shell.update(cx, |s, cx| {
        s.choose_filter(Filter::Matte, cx);
        s.choose_filter(Filter::Mono, cx);
    });
    settle(cx);
    assert_eq!(filter_of(cx, &shell), Filter::Mono);
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!steps(cx, &shell).can_undo, "one step only");

    // back to the original before the filter is done: nothing happens at all
    shell.update(cx, |s, cx| {
        s.choose_filter(Filter::Matte, cx);
        s.choose_filter(Filter::Original, cx);
    });
    settle(cx);
    assert_eq!(shown_of(cx, &shell), colourful().data());
    assert!(!steps(cx, &shell).can_undo);
}

#[gpui_kit::test]
fn nothing_saves_a_filter_that_is_still_being_applied(cx: &mut TestAppContext) {
    let (handle, shell) = stylize_window(cx);
    save_after(cx, handle, &shell, |s, cx| s.choose_filter(Filter::Deep, cx));
    assert!(!dialog_open(cx, handle));
    assert!(status(cx, &shell).1.contains("Still applying"));
}

#[gpui_kit::test]
fn less_shows_two_rows_and_more_brings_the_rest_back(cx: &mut TestAppContext) {
    let (handle, shell) = stylize_window(cx);
    // tall enough for the button under four rows
    cx.simulate_window_resize(handle, size(px(800.), px(900.)));
    draw(cx, handle);
    let there = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("filter-Faded").is_some()
        })
        .unwrap()
    };
    assert!(there(cx));
    click(cx, handle, "filters-more");
    assert!(!there(cx));
    click(cx, handle, "filters-more");
    assert!(there(cx));
    assert_eq!(filter_of(cx, &shell), Filter::Original);
}

#[gpui_kit::test]
fn no_window_width_squeezes_a_filter_picture(cx: &mut TestAppContext) {
    let (handle, _shell) = stylize_window(cx);
    for width in (400..=800).step_by(10) {
        cx.simulate_window_resize(handle, size(px(width as f32), px(900.)));
        draw(cx, handle);
        let cell = cx.update_window(handle, |_, window, _| window.find("filter-Crisp").bounds().size.width).unwrap();
        assert!(cell >= px(60.), "{width}: {cell:?}");
    }
}

// ---- Repair ----

/// Grey, with a red square left and right of the middle.
fn spotted() -> Arc<PixelBuffer> {
    let data = (0..400u32 * 200).flat_map(|i| {
        let (x, y) = (i % 400, i / 400);
        let spot = (90..110).contains(&y) && ((140..160).contains(&x) || (240..260).contains(&x));
        if spot { [255, 0, 0, 255] } else { [90, 90, 90, 255] }
    });
    Arc::new(PixelBuffer::new(400, 200, PixelFormat::Rgba8, data.collect()).unwrap())
}

/// The Repair tab over `spotted`, which is shown at 100%.
fn repair_window(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let (handle, shell) = open(cx, true);
    shell.update(cx, |s, cx| s.show_image("b.png", spotted(), cx));
    press(cx, handle, "ctrl-shift-x");
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Repair, cx));
    draw(cx, handle);
    (handle, shell)
}

/// Paint from one place of the picture to another, without waiting for the fill.
fn brush(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, from: (f32, f32), to: (f32, f32)) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let middle = window.find("canvas").bounds().center();
        // at 100% an image pixel is a device pixel
        let scale = window.scale_factor();
        let at = |p: (f32, f32)| middle + point(px((p.0 - 200.) / scale), px((p.1 - 100.) / scale));
        window.drag(at(from), at(to), cx);
        window.render_frame(cx);
    })
    .unwrap();
}

fn red_at(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, x: u32, y: u32) -> u8 {
    shown_of(cx, shell)[((y * 400 + x) * 4) as usize]
}

fn removing(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> bool {
    cx.update(|cx| shell.read(cx).is_removing())
}

#[gpui_kit::test]
fn a_brush_stroke_removes_what_it_covers_as_one_step(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    assert_eq!(factor(cx, &shell), Some(1.0));
    brush(cx, handle, (145., 100.), (155., 100.));
    assert!(removing(cx, &shell));
    settle(cx);
    assert_eq!(red_at(cx, &shell, 150, 100), 90, "the left square is gone");
    assert_eq!(red_at(cx, &shell, 250, 100), 255, "the right one stays");

    // a second one adds to the first
    brush(cx, handle, (245., 100.), (255., 100.));
    settle(cx);
    assert_eq!((red_at(cx, &shell, 150, 100), red_at(cx, &shell, 250, 100)), (90, 90));
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!((red_at(cx, &shell, 150, 100), red_at(cx, &shell, 250, 100)), (90, 255));
    shell.update(cx, |s, cx| s.undo(cx));
    assert!(!steps(cx, &shell).can_undo, "two steps only");
}

#[gpui_kit::test]
fn a_single_press_is_a_dab(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    brush(cx, handle, (150., 100.), (150., 100.));
    settle(cx);
    assert_eq!((red_at(cx, &shell, 150, 100), red_at(cx, &shell, 250, 100)), (90, 255));
}

#[gpui_kit::test]
fn painting_does_not_pan(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    shell.update(cx, |s, cx| s.show_image("c.png", image(2000, 1000), cx));
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Repair, cx));
    press(cx, handle, "ctrl-1");
    draw(cx, handle);
    let before = cx.update(|cx| shell.read(cx).pan_offset());
    brush(cx, handle, (150., 100.), (250., 100.));
    assert_eq!(cx.update(|cx| shell.read(cx).pan_offset()), before);
}

#[gpui_kit::test]
fn the_brush_size_slider_does_not_paint(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    cx.update_window(handle, |_, window, cx| {
        let row = window.find("brush-size").bounds();
        let from = point(row.center().x, row.bottom() - px(8.));
        window.drag(from, from + point(px(40.), px(0.)), cx);
    })
    .unwrap();
    assert!(!removing(cx, &shell));
    assert!(!steps(cx, &shell).can_undo);
}

#[gpui_kit::test]
fn leaving_or_undoing_while_removing_drops_the_result(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    brush(cx, handle, (145., 100.), (155., 100.));
    settle(cx);
    brush(cx, handle, (245., 100.), (255., 100.));
    shell.update(cx, |s, cx| s.undo(cx));
    settle(cx);
    assert!(!removing(cx, &shell));
    assert_eq!(shown_of(cx, &shell), spotted().data());

    brush(cx, handle, (245., 100.), (255., 100.));
    click(cx, handle, "edit-back");
    settle(cx);
    assert_eq!(edit_status(cx, &shell), None, "a late result must not reopen edit mode");
    assert_eq!(shown_of(cx, &shell), spotted().data());
}

#[gpui_kit::test]
fn nothing_saves_while_removing(cx: &mut TestAppContext) {
    let (handle, shell) = repair_window(cx);
    brush(cx, handle, (145., 100.), (155., 100.));
    save_after(cx, handle, &shell, |_, _| {});
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Crop, cx));
    assert!(!dialog_open(cx, handle));
    assert!(status(cx, &shell).1.contains("Still applying"));
    assert_eq!(cx.update(|cx| shell.read(cx).edit_tab()), Some(EditTab::Repair));
}

// ---- Markup ----

/// Markup over `spotted`, which is shown at 100%; the default ink is red.
fn markup_window(cx: &mut TestAppContext) -> (gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let (handle, shell) = open(cx, true);
    shell.update(cx, |s, cx| s.show_image("b.png", spotted(), cx));
    press(cx, handle, "ctrl-shift-x");
    click(cx, handle, "edit-markup");
    draw(cx, handle);
    (handle, shell)
}

fn pixel_at(cx: &mut TestAppContext, shell: &Entity<ViewerShell>, x: u32, y: u32) -> [u8; 3] {
    let data = shown_of(cx, shell);
    let width = cx.update(|cx| shell.read(cx).picture().unwrap().width());
    let i = ((y * width + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

const GREY: [u8; 3] = [90, 90, 90];
const INK: [u8; 3] = [232, 17, 35];

#[gpui_kit::test]
fn the_markup_button_opens_the_pen_and_its_controls(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    assert_eq!(cx.update(|cx| shell.read(cx).edit_tab()), Some(EditTab::Markup));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("markup-panel").is_some());
        assert!(window.try_find("repair-hint").is_none());
    })
    .unwrap();
    click(cx, handle, "edit-markup");
    assert_eq!(cx.update(|cx| shell.read(cx).edit_tab()), Some(EditTab::Crop));
}

#[gpui_kit::test]
fn quick_strokes_all_stay_and_are_one_step_each(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    brush(cx, handle, (30., 40.), (80., 40.));
    brush(cx, handle, (30., 160.), (80., 160.));
    assert_eq!((pixel_at(cx, &shell, 50, 40), pixel_at(cx, &shell, 50, 160)), (INK, INK));
    assert_eq!(pixel_at(cx, &shell, 50, 100), GREY);

    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!((pixel_at(cx, &shell, 50, 40), pixel_at(cx, &shell, 50, 160)), (INK, GREY));
    shell.update(cx, |s, cx| s.redo(cx));
    assert_eq!(pixel_at(cx, &shell, 50, 160), INK);
    shell.update(cx, |s, cx| {
        s.undo(cx);
        s.undo(cx);
    });
    assert!(!steps(cx, &shell).can_undo, "two steps only");
}

#[gpui_kit::test]
fn the_eraser_takes_ink_off_and_leaves_the_picture(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    brush(cx, handle, (130., 100.), (170., 100.));
    assert_eq!(pixel_at(cx, &shell, 150, 100), INK);
    click(cx, handle, "mark-eraser");
    brush(cx, handle, (120., 100.), (180., 100.));
    assert_eq!(shown_of(cx, &shell), spotted().data(), "the red square is the picture's own");

    // nothing to take off: no step
    shell.update(cx, |s, cx| s.undo(cx));
    shell.update(cx, |s, cx| s.undo(cx));
    brush(cx, handle, (30., 30.), (60., 30.));
    assert!(steps(cx, &shell).can_redo);
}

#[gpui_kit::test]
fn the_eraser_keeps_what_was_done_before_the_ink(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    shell.update(cx, |s, cx| s.turn(Transform::RotateRight, cx));
    draw(cx, handle);
    let turned = shown_of(cx, &shell);
    let across = |cx: &mut TestAppContext, half: f32| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let middle = window.find("canvas").bounds().center();
            window.drag(middle + point(px(-half), px(0.)), middle + point(px(half), px(0.)), cx);
            window.render_frame(cx);
        })
        .unwrap();
    };
    across(cx, 20.);
    assert_ne!(shown_of(cx, &shell), turned);
    click(cx, handle, "mark-eraser");
    across(cx, 30.);
    assert_eq!(shown_of(cx, &shell), turned);
}

#[gpui_kit::test]
fn an_ink_is_chosen_from_the_panel_and_takes_up_the_pen(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    click(cx, handle, "mark-eraser");
    click(cx, handle, "ink-7");
    brush(cx, handle, (30., 40.), (80., 40.));
    assert_eq!(pixel_at(cx, &shell, 50, 40), [0, 120, 215]);
}

#[gpui_kit::test]
fn the_pen_does_not_pan_and_the_size_slider_does_not_draw(cx: &mut TestAppContext) {
    let (handle, shell) = markup_window(cx);
    cx.update_window(handle, |_, window, cx| {
        let row = window.find("mark-size").bounds();
        let from = point(row.center().x, row.bottom() - px(8.));
        window.drag(from, from + point(px(40.), px(0.)), cx);
    })
    .unwrap();
    assert!(!steps(cx, &shell).can_undo);

    shell.update(cx, |s, cx| s.show_image("c.png", image(2000, 1000), cx));
    shell.update(cx, |s, cx| s.set_edit_tab(EditTab::Markup, cx));
    press(cx, handle, "ctrl-1");
    draw(cx, handle);
    let before = cx.update(|cx| shell.read(cx).pan_offset());
    brush(cx, handle, (150., 100.), (250., 100.));
    assert_eq!(cx.update(|cx| shell.read(cx).pan_offset()), before);
}

// ---- 18: tools on HDR pictures ----

/// An 8-bit HLG PNG on screen: float inside, though nothing in the file's depth says so.
fn hdr_window(tag: &str, cx: &mut TestAppContext) -> (TempDir, PathBuf, gpui_kit::AnyWindowHandle, Entity<ViewerShell>) {
    let dir = TempDir::new(tag);
    let hdr = dir.0.join("b.png");
    std::fs::write(&hdr, hlg_png(30, 10, 600)).unwrap();
    let (handle, shell) = open(cx, false);
    draw(cx, handle);
    open_path(cx, &shell, &hdr);
    draw(cx, handle);
    (dir, hdr, handle, shell)
}

fn picked(cx: &mut TestAppContext, shell: &Entity<ViewerShell>) -> (u8, u8, u8) {
    let c = cx.update(|cx| shell.read(cx).picking().hover().expect("over the image").color);
    (c.r, c.g, c.b)
}

#[gpui_kit::test]
fn the_picker_reads_an_hdr_picture_as_it_is_shown(cx: &mut TestAppContext) {
    use iv_hdr::ToneOptions;
    let (_dir, _, handle, shell) = hdr_window("hdr-pick", cx);
    press(cx, handle, "ctrl-shift-c");
    cx.update_window(handle, |_, window, cx| {
        window.hover("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let mapped = picked(cx, &shell);
    // other tone settings, same resting cursor: the colour follows
    shell.update(cx, |s, cx| s.set_tone_options(ToneOptions { exposure: -4.0, ..Default::default() }, cx));
    assert_ne!(picked(cx, &shell), mapped);
}

#[gpui_kit::test]
fn save_as_writes_an_hdr_picture_as_shown_and_never_over_itself(cx: &mut TestAppContext) {
    let (dir, hdr, handle, shell) = hdr_window("hdr-save", cx);
    let before = std::fs::read(&hdr).unwrap();

    press(cx, handle, "ctrl-s");
    choose_file(cx, handle);
    cx.simulate_new_path_selection(|_| Some(hdr.clone()));
    settle(cx);
    assert_eq!(std::fs::read(&hdr).unwrap(), before);
    assert!(status(cx, &shell).1.contains("range would be lost"), "{:?}", status(cx, &shell));

    let copy = dir.0.join("copy.png");
    press(cx, handle, "ctrl-s");
    choose_file(cx, handle);
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(cx);
    let saved = image::open(&copy).expect("written").into_rgb8();
    assert_eq!(saved.dimensions(), (30, 10));
    assert_ne!(saved.get_pixel(0, 0).0, [200, 200, 200], "the shown colours, not the file's signal");
    assert!(status(cx, &shell).1.contains("tone mapped"), "{:?}", status(cx, &shell));
}

#[gpui_kit::test]
fn a_resized_hdr_picture_is_8_bit_and_still_guards_its_file(cx: &mut TestAppContext) {
    let (_dir, hdr, handle, shell) = hdr_window("hdr-resize", cx);
    let before = std::fs::read(&hdr).unwrap();
    resize_to(cx, &shell, 15, 5);
    let format = |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).picture().unwrap().format());
    assert_eq!(format(cx), iv_core::PixelFormat::Rgba8);
    assert_eq!(image_size(cx, &shell), Some((15, 5)));

    press(cx, handle, "ctrl-shift-s");
    choose_file(cx, handle);
    cx.simulate_new_path_selection(|_| Some(hdr.clone()));
    settle(cx);
    assert_eq!(std::fs::read(&hdr).unwrap(), before);
    assert!(status(cx, &shell).1.contains("range would be lost"), "{:?}", status(cx, &shell));

    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(format(cx), iv_core::PixelFormat::Rgba16F, "back to the whole range");
}

#[gpui_kit::test]
fn an_hdr_picture_can_be_copied_and_printed(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let (_dir, _, handle, shell) = hdr_window("hdr-out", cx);
    shell.update(cx, |s, cx| s.copy_image(cx));
    settle(cx);
    assert!(status(cx, &shell).1.contains("Copied the image"), "{:?}", status(cx, &shell));
    assert!(cx.read_from_clipboard().is_some());

    press(cx, handle, "ctrl-p");
    settle(cx);
    assert!(cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx)).unwrap());
    assert!(!status(cx, &shell).1.contains("Preparing"), "{:?}", status(cx, &shell));

    shell.update(cx, |s, cx| {
        let settings = iv_print::PrintSettings { printer: Some("bad\nname".into()), ..Default::default() };
        s.run_print(settings, cx);
    });
    settle(cx);
    // the pages were drawn: what fails is only the made-up printer
    assert!(status(cx, &shell).1.contains("printer name"), "{:?}", status(cx, &shell));
}

fn windows(cx: &mut TestAppContext) -> usize {
    cx.run_until_parked();
    cx.windows().len()
}

fn projector_window(cx: &mut TestAppContext, main: gpui_kit::AnyWindowHandle) -> gpui_kit::AnyWindowHandle {
    cx.windows().into_iter().find(|w| *w != main).expect("a projector window")
}

#[gpui_kit::test]
fn the_projector_opens_once_and_closes_by_key_or_escape(cx: &mut TestAppContext) {
    let (handle, shell) = open(cx, true);
    draw(cx, handle);
    // twice before the window exists
    press(cx, handle, "f9");
    press(cx, handle, "f9");
    assert_eq!(windows(cx), 2);
    press(cx, handle, "f9");
    assert_eq!(windows(cx), 1);
    assert!(!cx.update(|cx| shell.read(cx).is_projecting()));

    // closed from its own side: the next press opens a new one
    for key in ["escape", "f9"] {
        press(cx, handle, "f9");
        assert_eq!(windows(cx), 2);
        let projector = projector_window(cx, handle);
        draw(cx, projector);
        press(cx, projector, key);
        assert_eq!(windows(cx), 1, "{key}");
        assert!(!cx.update(|cx| shell.read(cx).is_projecting()), "{key}");
    }
}

#[gpui_kit::test]
fn the_projector_draws_through_file_changes_and_closes_with_the_main_window(cx: &mut TestAppContext) {
    let dir = TempDir::new("projector");
    let still = dir.png("b.png", 30, 10);
    gif(&dir, "a.gif");
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &still);
    draw(cx, handle);
    press(cx, handle, "f9");
    assert_eq!(windows(cx), 2);
    let projector = projector_window(cx, handle);
    // drawing it after each change must not fail: next file, its frames, an unreadable one
    draw(cx, projector);
    press(cx, handle, "left");
    settle(cx);
    draw(cx, projector);
    pass(cx, 500);
    draw(cx, projector);
    shell.update(cx, |s, cx| s.open_path(dir.0.join("missing.png"), cx));
    settle(cx);
    draw(cx, projector);

    cx.update_window(handle, |_, window, _| window.remove_window()).unwrap();
    drop(shell);
    // the entity is released at the next flush of effects
    cx.update(|_| ());
    assert_eq!(windows(cx), 0);
}

#[gpui_kit::test]
fn a_slideshow_leaves_the_main_window_alone_when_projecting(cx: &mut TestAppContext) {
    let dir = TempDir::new("projected-show");
    let a = dir.png("a.png", 10, 10);
    dir.png("b.png", 20, 10);
    let (handle, shell) = open(cx, false);
    open_path(cx, &shell, &a);
    draw(cx, handle);
    press(cx, handle, "f9");
    assert_eq!(windows(cx), 2);
    press(cx, handle, "f5");
    assert!(cx.update(|cx| shell.read(cx).is_slideshow()));
    assert!(!cx.update_window(handle, |_, window, _| window.is_fullscreen()).unwrap());
}

#[gpui_kit::test]
fn exposure_is_the_picture_s_own_and_the_mode_is_every_picture_s(cx: &mut TestAppContext) {
    use iv_hdr::Operator;
    let (dir, hdr, handle, shell) = hdr_window("hdr-exposure", cx);
    let sdr = dir.png("c.png", 30, 10);
    let exposure = |cx: &mut TestAppContext| cx.update(|cx| shell.read(cx).exposure());
    assert!(shows(cx, handle, "bottom-hdr"));
    press(cx, handle, "ctrl-shift-c");
    cx.update_window(handle, |_, window, cx| {
        window.hover("canvas", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let neutral = picked(cx, &shell);

    shell.update(cx, |s, cx| s.set_exposure(-4.0, cx));
    assert_ne!(picked(cx, &shell), neutral, "what is picked is what is seen");
    // neither another mode nor a file that fails to open touches it
    shell.update(cx, |s, cx| s.set_tone_mode(Operator::Filmic, cx));
    shell.update(cx, |s, cx| s.open_path(dir.0.join("missing.png"), cx));
    settle(cx);
    assert_eq!(exposure(cx), -4.0);
    assert_eq!(cx.update(|cx| shell.read(cx).config().tone_map.exposure), 0.0, "never a setting");

    open_path(cx, &shell, &sdr);
    draw(cx, handle);
    assert_eq!(exposure(cx), 0.0, "another file starts neutral");
    assert!(!shows(cx, handle, "bottom-hdr"), "nothing to map in an 8-bit picture");
    open_path(cx, &shell, &hdr);
    draw(cx, handle);
    assert!(shows(cx, handle, "bottom-hdr"));
    assert_eq!(cx.update(|cx| shell.read(cx).config().tone_map.operator), Operator::Filmic);
}

#[gpui_kit::test]
fn escape_closes_the_hdr_popover_and_not_full_screen(cx: &mut TestAppContext) {
    let (_dir, _, handle, shell) = hdr_window("hdr-escape", cx);
    // opening and closing it sets nothing
    let settings = |cx: &mut TestAppContext| {
        cx.update(|cx| (shell.read(cx).exposure(), shell.read(cx).config().tone_map))
    };
    let before = settings(cx);
    let full_screen = |cx: &mut TestAppContext| cx.update_window(handle, |_, window, _| window.is_fullscreen()).unwrap();
    press(cx, handle, "f11");
    draw(cx, handle);
    cx.update_window(handle, |_, window, cx| window.click("bottom-hdr", cx)).unwrap();
    cx.run_until_parked();
    draw(cx, handle);
    assert!(shows(cx, handle, "bottom-hdr-content"), "the popover is open");
    press(cx, handle, "escape");
    draw(cx, handle);
    assert!(!shows(cx, handle, "bottom-hdr-content"));
    assert!(full_screen(cx), "only the popover closed");
    assert_eq!(settings(cx), before);
}

#[gpui_kit::test]
fn the_arrows_step_the_exposure_slider_and_not_the_folder_once_it_is_used(cx: &mut TestAppContext) {
    let (dir, hdr, handle, shell) = hdr_window("hdr-arrows", cx);
    dir.png("c.png", 30, 10);
    open_path(cx, &shell, &hdr);
    draw(cx, handle);
    cx.update_window(handle, |_, window, cx| window.click("bottom-hdr", cx)).unwrap();
    cx.run_until_parked();
    draw(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        let slider = window.find("bottom-hdr-content").bounds();
        let at = point(slider.center().x - px(60.), slider.bottom() - px(8.));
        window.drag(at, at - point(px(30.), px(0.)), cx);
    })
    .unwrap();
    cx.run_until_parked();
    draw(cx, handle);
    let dragged = cx.update(|cx| shell.read(cx).exposure());
    assert!(dragged < 0.0, "the drag reached the slider, got {dragged}");

    press(cx, handle, "right");
    settle(cx);
    cx.update(|cx| {
        assert_eq!(shell.read(cx).current_file(), Some(hdr.as_path()), "the folder stayed");
        assert!(shell.read(cx).exposure() >= dragged);
    });
}

#[gpui_kit::test]
fn the_window_is_named_after_the_picture_on_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("window-title");
    let first = dir.png("a.png", 8, 8);
    dir.png("b.png", 8, 8);
    let (handle, shell) = open(cx, false);
    let title = |cx: &mut TestAppContext| {
        draw(cx, handle);
        gpui_kit::VisualTestContext::from_window(handle, cx).window_title().unwrap_or_default()
    };
    assert_eq!(title(cx), "ImageViewPlus");
    open_path(cx, &shell, &first);
    assert_eq!(title(cx), "a.png - ImageViewPlus");
    press(cx, handle, "right");
    settle(cx);
    assert_eq!(title(cx), "b.png - ImageViewPlus");
}
