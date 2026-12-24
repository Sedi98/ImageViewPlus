//! Hotkey model: the invariant text form ("Ctrl+Shift+O"), the default table and the merge of user
//! overrides with conflict detection. GPU-free and GPUI-free; the shell maps `Binding`s to real actions.

use std::collections::BTreeMap;
use std::fmt;

/// Value in the config that unbinds an action completely (so its defaults do not come back).
pub const UNBOUND: &str = "None";

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Canonical key name: a single upper-case character or a name from `NAMED`.
    key: String,
}

/// Canonical names of non-character keys. `+` and `,` are spelled out so `+` can separate tokens.
const NAMED: &[&str] = &[
    "Left", "Right", "Up", "Down", "PageUp", "PageDown", "Home", "End", "Enter", "Escape", "Space",
    "Tab", "Backspace", "Delete", "Insert", "Plus", "Comma",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    NoKey,
    TwoKeys,
    UnknownKey(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty hotkey"),
            Self::NoKey => write!(f, "hotkey has only modifiers"),
            Self::TwoKeys => write!(f, "hotkey has more than one key"),
            Self::UnknownKey(k) => write!(f, "unknown key '{k}'"),
        }
    }
}

fn canonical_key(token: &str) -> Option<String> {
    if let Some(n) = NAMED.iter().find(|n| n.eq_ignore_ascii_case(token)) {
        return Some((*n).to_owned());
    }
    let lower = token.to_ascii_lowercase();
    if let Some(num) = lower.strip_prefix('f')
        && let Ok(n) = num.parse::<u8>()
        && (1..=24).contains(&n)
    {
        return Some(format!("F{n}"));
    }
    let mut chars = token.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_graphic() && c != '+' && c != ',' => {
            Some(c.to_ascii_uppercase().to_string())
        }
        _ => None,
    }
}

impl Hotkey {
    pub fn parse(text: &str) -> Result<Hotkey, ParseError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(ParseError::Empty);
        }
        let mut hk = Hotkey { ctrl: false, alt: false, shift: false, key: String::new() };
        for token in text.split('+').map(str::trim) {
            match token.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hk.ctrl = true,
                "alt" => hk.alt = true,
                "shift" => hk.shift = true,
                _ => {
                    if !hk.key.is_empty() {
                        return Err(ParseError::TwoKeys);
                    }
                    hk.key = canonical_key(token)
                        .ok_or_else(|| ParseError::UnknownKey(token.to_owned()))?;
                }
            }
        }
        if hk.key.is_empty() { Err(ParseError::NoKey) } else { Ok(hk) }
    }

    /// From a pressed key as the window reports it (`key` is GPUI's lower-case name, "a", "left",
    /// "pagedown", "+"). A modifier on its own, or a key this model has no name for, gives `None`.
    pub fn from_keystroke(ctrl: bool, alt: bool, shift: bool, key: &str) -> Option<Hotkey> {
        let name = match key {
            "+" => "Plus",
            "," => "Comma",
            k => k,
        };
        Some(Hotkey { ctrl, alt, shift, key: canonical_key(name)? })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// GPUI keystroke syntax, e.g. "ctrl-shift-o".
    pub fn to_gpui(&self) -> String {
        let key = match self.key.as_str() {
            "Plus" => "+".to_owned(),
            "Comma" => ",".to_owned(),
            k => k.to_ascii_lowercase(),
        };
        let mut out = String::new();
        for (on, name) in [(self.ctrl, "ctrl"), (self.alt, "alt"), (self.shift, "shift")] {
            if on {
                out.push_str(name);
                out.push('-');
            }
        }
        out + &key
    }
}

/// The invariant form: modifiers in the order Ctrl, Alt, Shift, then the key.
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

const SHOW_FILE_KEY: &str = if cfg!(windows) {
    "action.showInExplorer.windows"
} else if cfg!(target_os = "macos") {
    "action.showInExplorer.macos"
} else {
    "action.showInExplorer.other"
};

/// An action the user can bind, with its default hotkeys.
pub struct ActionDef {
    pub id: &'static str,
    /// Key of the name in `locales/*.json`.
    pub text_key: &'static str,
    pub defaults: &'static [&'static str],
}

pub const ACTIONS: &[ActionDef] = &[
    ActionDef { id: "zoomIn", text_key: "action.zoomIn", defaults: &["Ctrl+=", "Ctrl+Plus"] },
    ActionDef { id: "zoomOut", text_key: "action.zoomOut", defaults: &["Ctrl+-"] },
    ActionDef { id: "fitToWindow", text_key: "action.fitToWindow", defaults: &["Ctrl+0"] },
    ActionDef { id: "actualSize", text_key: "action.actualSize", defaults: &["Ctrl+1"] },
    ActionDef { id: "openFile", text_key: "action.openFile", defaults: &["Ctrl+O"] },
    ActionDef { id: "nextImage", text_key: "action.nextImage", defaults: &["Right", "PageDown"] },
    ActionDef { id: "previousImage", text_key: "action.previousImage", defaults: &["Left", "PageUp"] },
    ActionDef { id: "panLeft", text_key: "action.panLeft", defaults: &["Shift+Left"] },
    ActionDef { id: "panRight", text_key: "action.panRight", defaults: &["Shift+Right"] },
    ActionDef { id: "panUp", text_key: "action.panUp", defaults: &["Shift+Up"] },
    ActionDef { id: "panDown", text_key: "action.panDown", defaults: &["Shift+Down"] },
    ActionDef { id: "overwriteImage", text_key: "action.overwriteImage", defaults: &["Ctrl+S"] },
    ActionDef { id: "saveImage", text_key: "action.saveImage", defaults: &["Ctrl+Shift+S"] },
    ActionDef { id: "openSettings", text_key: "action.openSettings", defaults: &["Ctrl+Comma"] },
    ActionDef { id: "colorPicker", text_key: "action.colorPicker", defaults: &["Ctrl+Shift+C"] },
    ActionDef { id: "cropImage", text_key: "action.cropImage", defaults: &["Ctrl+Shift+X"] },
    ActionDef { id: "rotateRight", text_key: "action.rotateRight", defaults: &["Ctrl+R"] },
    ActionDef { id: "rotateLeft", text_key: "action.rotateLeft", defaults: &["Ctrl+L"] },
    ActionDef { id: "resizeImage", text_key: "action.resizeImage", defaults: &["Ctrl+Shift+R"] },
    ActionDef { id: "printImage", text_key: "action.printImage", defaults: &["Ctrl+P"] },
    ActionDef { id: "playPause", text_key: "action.playPause", defaults: &["Space"] },
    ActionDef { id: "previousFrame", text_key: "action.previousFrame", defaults: &["Comma"] },
    ActionDef { id: "nextFrame", text_key: "action.nextFrame", defaults: &["."] },
    ActionDef { id: "deleteImage", text_key: "action.deleteImage", defaults: &["Delete"] },
    ActionDef { id: "copyImage", text_key: "action.copyImage", defaults: &["Ctrl+C"] },
    ActionDef { id: "showInExplorer", text_key: SHOW_FILE_KEY, defaults: &["Ctrl+Shift+F"] },
    ActionDef { id: "imageInfo", text_key: "action.imageInfo", defaults: &["Ctrl+I"] },
    ActionDef { id: "fullScreen", text_key: "action.fullScreen", defaults: &["F11"] },
    ActionDef { id: "filmstrip", text_key: "action.filmstrip", defaults: &["Ctrl+T"] },
    ActionDef { id: "slideshow", text_key: "action.slideshow", defaults: &["F5"] },
    ActionDef { id: "projector", text_key: "action.projector", defaults: &["F9"] },
    ActionDef { id: "externalTool", text_key: "action.externalTool", defaults: &["Ctrl+Shift+E"] },
    ActionDef { id: "undo", text_key: "action.undo", defaults: &["Ctrl+Z"] },
    ActionDef { id: "redo", text_key: "action.redo", defaults: &["Ctrl+Y"] },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub action: &'static str,
    pub hotkey: Hotkey,
}

/// A hotkey wanted by two actions: `kept` has it, `dropped` lost it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub hotkey: Hotkey,
    pub kept: &'static str,
    pub dropped: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resolved {
    pub bindings: Vec<Binding>,
    pub conflicts: Vec<Conflict>,
    /// User entries that were not used: unknown action id or unparseable hotkey (text kept for the UI).
    pub ignored: Vec<(String, String)>,
}

impl Resolved {
    pub fn for_action(&self, id: &str) -> Vec<&Hotkey> {
        self.bindings.iter().filter(|b| b.action == id).map(|b| &b.hotkey).collect()
    }
}

/// Merges `user` (action id -> one hotkey text, or `UNBOUND`) over the defaults.
/// A user entry replaces every default of its action. User bindings win over defaults;
/// between two user bindings the action listed first in `ACTIONS` wins. Deterministic.
pub fn resolve(user: &BTreeMap<String, String>) -> Resolved {
    let mut out = Resolved::default();
    let mut owner: BTreeMap<Hotkey, &'static str> = BTreeMap::new();
    let mut overridden: Vec<&'static str> = Vec::new();

    let mut claim = |out: &mut Resolved, action: &'static str, hk: Hotkey| match owner.get(&hk) {
        Some(&kept) if kept != action => {
            out.conflicts.push(Conflict { hotkey: hk, kept, dropped: action });
        }
        Some(_) => {}
        None => {
            owner.insert(hk.clone(), action);
            out.bindings.push(Binding { action, hotkey: hk });
        }
    };

    for (id, text) in user.iter().filter(|(id, _)| !ACTIONS.iter().any(|a| a.id == id.as_str())) {
        out.ignored.push((id.clone(), text.clone()));
    }
    // table order, so a clash between two user bindings is decided by the table
    for def in ACTIONS {
        let Some(text) = user.get(def.id) else { continue };
        if text.trim().eq_ignore_ascii_case(UNBOUND) {
            overridden.push(def.id);
            continue;
        }
        match Hotkey::parse(text) {
            Ok(hk) => {
                overridden.push(def.id);
                claim(&mut out, def.id, hk);
            }
            Err(_) => out.ignored.push((def.id.to_owned(), text.clone())),
        }
    }

    for def in ACTIONS.iter().filter(|a| !overridden.contains(&a.id)) {
        for text in def.defaults {
            let hk = Hotkey::parse(text).expect("default hotkeys are valid");
            claim(&mut out, def.id, hk);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn parse_normalizes_case_and_modifier_order() {
        let a = Hotkey::parse("shift+CTRL+o").unwrap();
        assert_eq!(a.to_string(), "Ctrl+Shift+O");
        assert_eq!(Hotkey::parse(&a.to_string()).unwrap(), a, "roundtrip");
        assert_eq!(Hotkey::parse("pagedown").unwrap().to_string(), "PageDown");
        assert_eq!(Hotkey::parse("f5").unwrap().to_string(), "F5");
        assert_eq!(Hotkey::parse("Control+ctrl+X").unwrap().to_string(), "Ctrl+X");
    }

    #[test]
    fn parse_rejects_bad_input() {
        assert_eq!(Hotkey::parse(""), Err(ParseError::Empty));
        assert_eq!(Hotkey::parse("Ctrl+Shift"), Err(ParseError::NoKey));
        assert_eq!(Hotkey::parse("Ctrl+A+B"), Err(ParseError::TwoKeys));
        assert!(matches!(Hotkey::parse("Ctrl+Banana"), Err(ParseError::UnknownKey(_))));
        assert!(matches!(Hotkey::parse("F25"), Err(ParseError::UnknownKey(_))));
        assert!(Hotkey::parse("Ctrl+").is_err());
    }

    #[test]
    fn plus_and_comma_are_spelled_out() {
        let p = Hotkey::parse("Ctrl+Plus").unwrap();
        assert_eq!(p.to_gpui(), "ctrl-+");
        assert_eq!(Hotkey::parse("ctrl+comma").unwrap().to_gpui(), "ctrl-,");
        assert_eq!(Hotkey::parse("Ctrl+=").unwrap().to_gpui(), "ctrl-=");
    }

    #[test]
    fn from_keystroke_maps_window_key_names() {
        let k = |c, a, s, key: &str| Hotkey::from_keystroke(c, a, s, key).map(|h| h.to_string());
        assert_eq!(k(true, false, false, "o").as_deref(), Some("Ctrl+O"));
        assert_eq!(k(false, false, true, "pagedown").as_deref(), Some("Shift+PageDown"));
        assert_eq!(k(true, false, false, "+").as_deref(), Some("Ctrl+Plus"));
        assert_eq!(k(true, false, false, ",").as_deref(), Some("Ctrl+Comma"));
        assert_eq!(k(false, false, false, "f12").as_deref(), Some("F12"));
        for modifier_only in ["control", "shift", "alt", "platform", "function", ""] {
            assert_eq!(k(true, false, false, modifier_only), None, "{modifier_only:?}");
        }
        // what it makes always parses back to itself
        let h = Hotkey::from_keystroke(true, true, true, "left").unwrap();
        assert_eq!(Hotkey::parse(&h.to_string()).unwrap(), h);
    }

    #[test]
    fn to_gpui_form() {
        assert_eq!(Hotkey::parse("Ctrl+Alt+Shift+PageUp").unwrap().to_gpui(), "ctrl-alt-shift-pageup");
        assert_eq!(Hotkey::parse("Right").unwrap().to_gpui(), "right");
    }

    #[test]
    fn defaults_parse_and_do_not_conflict() {
        let r = resolve(&BTreeMap::new());
        assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
        assert!(r.ignored.is_empty());
        let total: usize = ACTIONS.iter().map(|a| a.defaults.len()).sum();
        assert_eq!(r.bindings.len(), total);
        for a in ACTIONS {
            assert!(!r.for_action(a.id).is_empty(), "{} has a default", a.id);
        }
    }

    #[test]
    fn action_ids_are_unique() {
        let mut ids: Vec<_> = ACTIONS.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ACTIONS.len());
    }

    #[test]
    fn user_entry_replaces_all_defaults_of_its_action() {
        let r = resolve(&user(&[("nextImage", "N")]));
        let keys: Vec<_> = r.for_action("nextImage").iter().map(|h| h.to_string()).collect();
        assert_eq!(keys, ["N"]);
        assert_eq!(r.for_action("previousImage").len(), 2, "others untouched");
    }

    #[test]
    fn unbound_removes_defaults() {
        let r = resolve(&user(&[("openFile", "None")]));
        assert!(r.for_action("openFile").is_empty());
        assert!(r.ignored.is_empty());
    }

    #[test]
    fn user_binding_beats_default_and_reports_conflict() {
        // Right is the default of nextImage; the user gives it to zoomIn
        let r = resolve(&user(&[("zoomIn", "Right")]));
        assert_eq!(r.for_action("zoomIn").len(), 1);
        assert_eq!(r.for_action("nextImage").len(), 1, "PageDown stays");
        assert_eq!(
            r.conflicts,
            [Conflict { hotkey: Hotkey::parse("Right").unwrap(), kept: "zoomIn", dropped: "nextImage" }]
        );
    }

    #[test]
    fn two_user_bindings_on_one_key_are_decided_by_table_order() {
        let r = resolve(&user(&[("openFile", "Q"), ("zoomOut", "q")]));
        assert_eq!(r.for_action("zoomOut").len(), 1, "zoomOut is earlier in the table");
        assert!(r.for_action("openFile").is_empty());
        assert_eq!(r.conflicts.len(), 1);
        assert_eq!(r.conflicts[0].kept, "zoomOut");
    }

    #[test]
    fn unknown_action_and_bad_hotkey_are_ignored_and_default_kept() {
        let r = resolve(&user(&[("teleport", "T"), ("openFile", "Ctrl+Banana")]));
        assert_eq!(r.ignored.len(), 2);
        assert_eq!(r.for_action("openFile")[0].to_string(), "Ctrl+O");
    }

    #[test]
    fn same_action_same_key_twice_is_not_a_conflict() {
        let r = resolve(&user(&[("zoomIn", "Ctrl+=")]));
        assert!(r.conflicts.is_empty());
        assert_eq!(r.for_action("zoomIn").len(), 1);
    }
}
