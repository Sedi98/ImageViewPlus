//! The user's settings in `config.json`. Reading never fails: what cannot be understood keeps its
//! default without touching its neighbours.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use iv_hdr::{Operator, ToneOptions};
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};

/// A file of this name beside the executable keeps the settings in that folder.
pub const PORTABLE_MARKER: &str = ".ivportable";

pub const ZOOM_SPEED_RANGE: (f64, f64) = (0.1, 10.0);

const MODES: [(Operator, &str); 3] = [
    (Operator::Off, "Off"),
    (Operator::Reinhard, "Reinhard"),
    (Operator::Filmic, "Filmic"),
];

/// Light or dark: the system's choice, or one of the two whatever the system says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The name in the settings and in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name().eq_ignore_ascii_case(name))
    }
}

/// A program the user can open the current file with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTool {
    pub id: String,
    pub name: String,
    pub executable: String,
    /// `{file}` stands for the current file.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub tone_map: ToneOptions,
    pub theme: ThemeChoice,
    pub sort_descending: bool,
    pub show_checkerboard: bool,
    /// `None` is the theme's colour.
    pub background: Option<[u8; 3]>,
    pub zoom_speed: f64,
    /// Action id to hotkey text.
    pub hotkeys: BTreeMap<String, String>,
    /// Options a tool keeps for itself; every value is an object.
    pub tools: BTreeMap<String, Value>,
    pub external_tools: Vec<ExternalTool>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tone_map: ToneOptions::default(),
            theme: ThemeChoice::default(),
            sort_descending: false,
            show_checkerboard: true,
            background: None,
            zoom_speed: 1.0,
            hotkeys: BTreeMap::new(),
            tools: BTreeMap::new(),
            external_tools: Vec::new(),
        }
    }
}

/// "#RRGGBB", the `#` optional.
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub fn color_to_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// An object whose values are still text, so that one bad value (a number out of range, say)
/// spoils only itself.
type Fields = BTreeMap<String, Box<RawValue>>;

fn read<T: DeserializeOwned>(value: &RawValue) -> Option<T> {
    serde_json::from_str(value.get()).ok()
}

fn field<T: DeserializeOwned>(fields: &Fields, key: &str) -> Option<T> {
    read(fields.get(key)?)
}

fn number(fields: &Fields, key: &str, default: f64) -> f64 {
    field::<f64>(fields, key).filter(|n| n.is_finite()).unwrap_or(default)
}

fn text(fields: &Fields, key: &str) -> Option<String> {
    field::<String>(fields, key)
}

fn is_hotkey(text: &str) -> bool {
    text.split('+').all(|token| !token.trim().is_empty())
}

fn tone_options(fields: &Fields) -> ToneOptions {
    let d = ToneOptions::default();
    let operator = text(fields, "mode")
        // "ACES" is what "Filmic" was saved as before
        .map(|mode| if mode.eq_ignore_ascii_case("ACES") { "Filmic".to_owned() } else { mode })
        .and_then(|mode| MODES.iter().find(|m| m.1.eq_ignore_ascii_case(&mode)))
        .map_or(d.operator, |m| m.0);
    ToneOptions {
        operator,
        // per picture, never a setting
        exposure: d.exposure,
        white_nits: number(fields, "referenceWhiteNits", d.white_nits),
        compression: number(fields, "highlightCompression", d.compression),
        saturation: number(fields, "saturation", d.saturation),
    }
}

fn external_tools(list: &[Box<RawValue>]) -> Vec<ExternalTool> {
    let mut seen = HashSet::new();
    list.iter()
        .filter_map(|entry| {
            let fields: Fields = read(entry)?;
            let required = |key| text(&fields, key).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            let id = required("id")?;
            let executable = required("executable")?;
            if !seen.insert(id.to_lowercase()) {
                return None;
            }
            Some(ExternalTool {
                name: required("name").unwrap_or_else(|| id.clone()),
                arguments: text(&fields, "arguments").unwrap_or_else(|| "{file}".to_owned()),
                id,
                executable,
            })
        })
        .collect()
}

fn parse(document: &str) -> Config {
    let d = Config::default();
    let document = document.strip_prefix('\u{feff}').unwrap_or(document);
    let Ok(doc) = serde_json::from_str::<Fields>(document) else { return d };
    let hotkeys = field::<Fields>(&doc, "hotkeys").unwrap_or_default();
    let tools = field::<Fields>(&doc, "tools").unwrap_or_default();
    Config {
        tone_map: field::<Fields>(&doc, "toneMap").map_or(d.tone_map, |f| tone_options(&f)),
        theme: text(&doc, "theme").and_then(|t| ThemeChoice::from_name(&t)).unwrap_or(d.theme),
        sort_descending: field(&doc, "sortDescending").unwrap_or(d.sort_descending),
        show_checkerboard: field(&doc, "showCheckerboard").unwrap_or(d.show_checkerboard),
        background: text(&doc, "canvasColor").and_then(|c| parse_color(&c)),
        zoom_speed: number(&doc, "zoomSpeed", d.zoom_speed).clamp(ZOOM_SPEED_RANGE.0, ZOOM_SPEED_RANGE.1),
        hotkeys: hotkeys
            .into_iter()
            .filter_map(|(action, v)| Some((action, read::<String>(&v).filter(|k| is_hotkey(k))?)))
            .collect(),
        tools: tools
            .into_iter()
            .filter_map(|(id, v)| Some((id, Value::Object(read::<Map<String, Value>>(&v)?))))
            .collect(),
        external_tools: field::<Vec<Box<RawValue>>>(&doc, "externalTools")
            .map_or(d.external_tools, |l| external_tools(&l)),
    }
}

fn render(config: &Config) -> String {
    let tone = config.tone_map;
    let mode = MODES.iter().find(|m| m.0 == tone.operator).map_or("Reinhard", |m| m.1);
    let external: Vec<Value> = config
        .external_tools
        .iter()
        .map(|t| json!({ "id": t.id, "name": t.name, "executable": t.executable, "arguments": t.arguments }))
        .collect();
    let mut doc = json!({
        "toneMap": {
            "mode": mode,
            "referenceWhiteNits": tone.white_nits,
            "highlightCompression": tone.compression,
            "saturation": tone.saturation,
        },
        "theme": config.theme.name(),
        "sortDescending": config.sort_descending,
        "showCheckerboard": config.show_checkerboard,
        "zoomSpeed": config.zoom_speed,
        "hotkeys": config.hotkeys,
        "tools": config.tools,
        "externalTools": external,
    });
    if let Some(color) = config.background {
        doc["canvasColor"] = color_to_hex(color).into();
    }
    format!("{doc:#}\n")
}

/// Write `contents` beside `path` and rename it over, so a reader never sees half a file.
fn write_atomically(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(contents)?;
            file.sync_all()
        })
        .and_then(|()| {
            // on Windows a scanner or indexer can hold the target for a moment
            let mut attempts = 1;
            loop {
                match fs::rename(&temporary, path) {
                    Err(_) if cfg!(windows) && attempts < 5 => {
                        thread::sleep(Duration::from_millis(20 * attempts));
                        attempts += 1;
                    }
                    done => break done,
                }
            }
        });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// `config.json` at one path.
pub struct ConfigStore {
    path: PathBuf,
    last_error: Option<String>,
}

impl ConfigStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), last_error: None }
    }

    /// The defaults for a missing file, and for an unreadable one, whose error is remembered.
    pub fn load(&mut self) -> Config {
        self.last_error = None;
        match fs::read(&self.path) {
            Ok(bytes) => std::str::from_utf8(&bytes).map_or_else(|_| Config::default(), parse),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    self.last_error = Some(e.to_string());
                }
                Config::default()
            }
        }
    }

    pub fn save(&mut self, config: &Config) -> bool {
        self.last_error = write_atomically(&self.path, render(config).as_bytes()).err().map(|e| e.to_string());
        self.last_error.is_none()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Where this system keeps a user's application settings, by the environment `var` reads:
/// `APPDATA` on Windows, `Library/Application Support` on macOS, else the XDG config folder.
/// `None` when the environment names none; a relative path names none.
pub fn user_config_dir(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let folder = |name| var(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
    if cfg!(windows) {
        folder("APPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| folder("HOME").map(|home| home.join(".config")))
    }
}

/// The folder of `config.json`: the executable's when the portable marker lies there, else
/// `default_dir`. A portable folder that cannot be written to is an error, not a fallback.
pub fn resolve_config_dir(exe_dir: &Path, default_dir: &Path) -> io::Result<PathBuf> {
    if !exe_dir.join(PORTABLE_MARKER).exists() {
        return Ok(default_dir.to_path_buf());
    }
    let probe = exe_dir.join(format!(".ivprobe-{}", std::process::id()));
    fs::File::create(&probe)?;
    fs::remove_file(&probe)?;
    Ok(exe_dir.to_path_buf())
}

#[cfg(test)]
mod tests;
