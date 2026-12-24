use std::collections::BTreeMap;

use std::rc::Rc;

use gpui_kit::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, NoAction, actions};
use iv_keys::Resolved;

actions!(
    viewer,
    [
        ZoomIn,
        ZoomOut,
        FitToWindow,
        ActualSize,
        OpenFile,
        SaveImage,
        OverwriteImage,
        NextImage,
        PreviousImage,
        PanLeft,
        PanRight,
        PanUp,
        PanDown,
        OpenSettings,
        ToggleColorPicker,
        ToggleCrop,
        ResizeImage,
        PrintImage,
        RunExternalTool,
        PlayPause,
        PreviousFrame,
        NextFrame,
        DeleteImage,
        CopyImage,
        ShowInExplorer,
        ImageInfo,
        FullScreen,
        ToggleFilmstrip,
        ToggleSlideshow,
        ToggleProjector,
        RotateLeft,
        RotateRight,
        Undo,
        Redo
    ]
);

/// Key context of the main view.
pub const CONTEXT: &str = "Viewer";

/// Key context around a slider: once Tab has focused it, the keys that step it are its own.
pub(crate) const SLIDER_CONTEXT: &str = "ViewerSlider";
const SLIDER_KEYS: [&str; 8] = ["left", "right", "up", "down", "home", "end", "pageup", "pagedown"];

/// The action for `id` (an `iv_keys::ACTIONS` id).
pub(crate) fn action(id: &str) -> Option<Box<dyn Action>> {
    Some(match id {
        "zoomIn" => Box::new(ZoomIn),
        "zoomOut" => Box::new(ZoomOut),
        "fitToWindow" => Box::new(FitToWindow),
        "actualSize" => Box::new(ActualSize),
        "openFile" => Box::new(OpenFile),
        "saveImage" => Box::new(SaveImage),
        "overwriteImage" => Box::new(OverwriteImage),
        "nextImage" => Box::new(NextImage),
        "previousImage" => Box::new(PreviousImage),
        "panLeft" => Box::new(PanLeft),
        "panRight" => Box::new(PanRight),
        "panUp" => Box::new(PanUp),
        "panDown" => Box::new(PanDown),
        "openSettings" => Box::new(OpenSettings),
        "colorPicker" => Box::new(ToggleColorPicker),
        "cropImage" => Box::new(ToggleCrop),
        "resizeImage" => Box::new(ResizeImage),
        "printImage" => Box::new(PrintImage),
        "externalTool" => Box::new(RunExternalTool),
        "playPause" => Box::new(PlayPause),
        "previousFrame" => Box::new(PreviousFrame),
        "nextFrame" => Box::new(NextFrame),
        "deleteImage" => Box::new(DeleteImage),
        "copyImage" => Box::new(CopyImage),
        "showInExplorer" => Box::new(ShowInExplorer),
        "imageInfo" => Box::new(ImageInfo),
        "fullScreen" => Box::new(FullScreen),
        "filmstrip" => Box::new(ToggleFilmstrip),
        "slideshow" => Box::new(ToggleSlideshow),
        "projector" => Box::new(ToggleProjector),
        "rotateLeft" => Box::new(RotateLeft),
        "rotateRight" => Box::new(RotateRight),
        "undo" => Box::new(Undo),
        "redo" => Box::new(Redo),
        _ => return None,
    })
}

fn bind(keys: &str, action: Box<dyn Action>, cx: &App) -> Option<KeyBinding> {
    let ctx = KeyBindingContextPredicate::parse(CONTEXT).ok()?;
    KeyBinding::load(keys, action, Some(Rc::new(ctx)), false, None, cx).ok()
}

/// Keystrokes this module bound last time, so a rebind can switch them off first.
/// (GPUI cannot remove one binding; a later `NoAction` binding on the same key shadows it.)
#[derive(Default)]
struct Bound(Vec<String>);

impl Global for Bound {}

/// Bind the hotkeys of `user` (action id -> hotkey text) over the defaults. Safe to call again
/// when the user changes a hotkey; the previous bindings of this module stop working.
/// Returns what was bound, with conflicts and ignored entries, for the settings UI.
pub fn apply_hotkeys(user: &BTreeMap<String, String>, cx: &mut App) -> Resolved {
    let resolved = iv_keys::resolve(user);
    let old = cx.try_global::<Bound>().map(|b| b.0.clone()).unwrap_or_default();
    let mut bindings: Vec<KeyBinding> = old
        .iter()
        .filter_map(|keys| bind(keys, Box::new(NoAction), cx))
        .collect();
    let mut now = Vec::new();
    for b in &resolved.bindings {
        let keys = b.hotkey.to_gpui();
        if let Some(kb) = action(b.action).and_then(|a| bind(&keys, a, cx)) {
            bindings.push(kb);
            now.push(keys);
        }
    }
    cx.bind_keys(bindings);
    cx.set_global(Bound(now));
    resolved
}

/// Register the default key bindings. Call once, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    // the component library's own texts, where it has the language
    gpui_kit::component::set_locale(iv_i18n::language());
    apply_hotkeys(&BTreeMap::new(), cx);
    // deeper than the viewer's context, so these win whatever the user binds there
    cx.bind_keys(SLIDER_KEYS.map(|key| KeyBinding::new(key, NoAction, Some(SLIDER_CONTEXT))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_action_has_a_gpui_binding() {
        for a in iv_keys::ACTIONS {
            assert!(action(a.id).is_some(), "{} is not mapped", a.id);
        }
        assert!(action("nope").is_none());
    }
}
