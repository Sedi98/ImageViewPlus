//! Light or dark, as the user chose or else as the operating system says, and the viewer's own
//! dark palette. This theme definition is the one place in the UI where raw colour values belong.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, BorrowAppContext as _, Global, Window};
use iv_config::ThemeChoice;

/// The user's choice and what the system last said, which counts while the choice is `System`.
#[derive(Default)]
struct Appearance {
    choice: ThemeChoice,
    system: Option<ThemeMode>,
}

impl Global for Appearance {}

fn apply(cx: &mut App) {
    let appearance = cx.default_global::<Appearance>();
    let (choice, system) = (appearance.choice, appearance.system);
    let mode = match choice {
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
        ThemeChoice::System => system.unwrap_or_else(|| cx.window_appearance().into()),
    };
    Theme::change(mode, None, cx);
}

fn system_says(window: &mut Window, cx: &mut App) {
    // the window's answer, not the application's, which Linux can get wrong
    let mode = window.appearance().into();
    cx.default_global::<Appearance>().system = Some(mode);
    apply(cx);
}

/// Take `choice` in every window, now and until the next one.
pub(crate) fn set_theme_choice(choice: ThemeChoice, cx: &mut App) {
    // every preview of the settings comes through here: only a new choice redraws the windows
    if cx.default_global::<Appearance>().choice != choice {
        cx.update_global::<Appearance, _>(|appearance, _| appearance.choice = choice);
        apply(cx);
    }
}

/// Take the system appearance for `window` now and whenever it changes, unless the user chose a
/// theme. The component library starts out light, so every window has to ask.
pub fn follow_system_theme(window: &mut Window, cx: &mut App) {
    install_palette(cx);
    Theme::global_mut(cx).sheet.margin_top = crate::toolbar::HEIGHT;
    system_says(window, cx);
    window.observe_window_appearance(system_says).detach();
}

/// The library's dark theme with a flat grey surface and a light blue accent. The light theme
/// stays as the library has it.
fn install_palette(cx: &mut App) {
    let mut dark = (**ThemeRegistry::global(cx).default_dark_theme()).clone();
    let c = &mut dark.colors;
    for (token, value) in [
        (&mut c.background, "#202020"),
        // the same as the background, so the title bar's gradient is flat
        (&mut c.title_bar, "#202020"),
        (&mut c.title_bar_border, "#202020"),
        (&mut c.status_bar, "#202020"),
        (&mut c.status_bar_border, "#2d2d2d"),
        (&mut c.slider_bar, "#4cc2ff"),
        (&mut c.slider_thumb, "#4cc2ff"),
        (&mut c.sidebar, "#272727"),
        (&mut c.accordion, "#2d2d2d"),
        (&mut c.group_box, "#272727"),
        (&mut c.popover, "#2b2b2b"),
        (&mut c.secondary, "#2d2d2d"),
        (&mut c.secondary_hover, "#383838"),
        (&mut c.secondary_active, "#404040"),
        (&mut c.accent, "#353535"),
        (&mut c.muted, "#2d2d2d"),
        (&mut c.muted_foreground, "#a0a0a0"),
        (&mut c.border, "#383838"),
        (&mut c.input, "#454545"),
        (&mut c.primary, "#4cc2ff"),
        (&mut c.primary_hover, "#47b1e8"),
        (&mut c.primary_active, "#42a1d2"),
        (&mut c.primary_foreground, "#000000"),
        (&mut c.ring, "#4cc2ff"),
    ] {
        *token = Some(value.into());
    }
    Theme::global_mut(cx).dark_theme = Rc::new(dark);
}
