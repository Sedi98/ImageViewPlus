//! The toolbar's menus as plain data (no GPUI), so what they offer is testable. "..." holds
//! the commands without a button of their own.

/// One line of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    /// An `iv_keys::ACTIONS` id; `label` is the text shown.
    Action { id: &'static str, label: String },
    Separator,
}

fn action(id: &'static str) -> MenuEntry {
    let label = iv_keys::ACTIONS.iter().find(|a| a.id == id).map_or(id, |a| a.label);
    MenuEntry::Action { id, label: label.to_owned() }
}

/// The "..." menu.
pub fn more() -> Vec<MenuEntry> {
    let tools = [("colorPicker", "Color picker"), ("cropImage", "Crop image"), ("resizeImage", "Resize image")]
        .map(|(id, label)| MenuEntry::Action { id, label: label.to_owned() })
        .to_vec();
    let groups = [
        ["openFile", "saveImage", "copyImage", "showInExplorer", "rotateLeft"].map(action).to_vec(),
        tools,
        ["zoomIn", "zoomOut", "fitToWindow", "actualSize", "fullScreen", "imageInfo", "filmstrip", "slideshow", "projector"].map(action).to_vec(),
        ["previousImage", "nextImage", "playPause", "previousFrame", "nextFrame"].map(action).to_vec(),
        vec![action("openSettings")],
    ];
    let mut entries = Vec::new();
    for group in groups {
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.extend(group);
    }
    entries
}

/// The "..." menu of edit mode: what works on the edited picture and has no button there.
pub fn editing() -> Vec<MenuEntry> {
    let mut entries = ["copyImage", "printImage", "resizeImage"].map(action).to_vec();
    entries.push(MenuEntry::Separator);
    entries.extend(["zoomIn", "zoomOut", "fitToWindow", "actualSize", "fullScreen"].map(action));
    entries.push(MenuEntry::Separator);
    entries.push(action("openSettings"));
    entries
}

/// The menu of the Save button in edit mode.
pub fn saving() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Action { id: "overwriteImage", label: "Save".to_owned() },
        MenuEntry::Action { id: "saveImage", label: "Save as\u{2026}".to_owned() },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(entries: &[MenuEntry]) -> Vec<&str> {
        entries
            .iter()
            .map(|e| match e {
                MenuEntry::Action { id, .. } => id,
                MenuEntry::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn every_bindable_command_has_a_button_or_a_menu_line() {
        let entries = more();
        let listed = ids(&entries);
        // toolbar buttons and keyboard-only commands (pans, the external tool) cover the rest
        let elsewhere = ["rotateRight", "printImage", "deleteImage", "externalTool", "panLeft", "panRight", "panUp", "panDown", "undo", "redo", "overwriteImage"];
        for a in iv_keys::ACTIONS {
            assert!(listed.contains(&a.id) != elsewhere.contains(&a.id), "{}", a.id);
        }
        for id in listed.iter().filter(|id| **id != "-") {
            assert!(iv_keys::ACTIONS.iter().any(|a| a.id == *id), "{id}");
        }
    }
}
