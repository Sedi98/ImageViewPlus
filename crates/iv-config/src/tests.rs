use super::*;

/// An empty folder of its own, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("iv-config-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn files(&self) -> Vec<String> {
        fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn full() -> Config {
    Config {
        tone_map: ToneOptions {
            operator: Operator::Filmic,
            exposure: 0.0,
            white_nits: 150.0,
            compression: 0.25,
            saturation: 0.5,
        },
        theme: ThemeChoice::Dark,
        sort_descending: true,
        show_checkerboard: false,
        background: Some([1, 0xAB, 255]),
        zoom_speed: 2.5,
        hotkeys: [("zoomIn".to_owned(), "Ctrl+Shift+Z".to_owned())].into(),
        tools: [("print".to_owned(), json!({ "copies": 2 }))].into(),
        external_tools: vec![ExternalTool {
            id: "a".into(),
            name: "A".into(),
            executable: "a.exe".into(),
            arguments: "-x {file}".into(),
        }],
    }
}

#[test]
fn everything_survives_a_save_and_a_load() {
    let folder = Folder::new("round");
    let path = folder.0.join("deeper").join("config.json");
    let mut store = ConfigStore::new(&path);
    assert!(store.save(&full()), "{:?}", store.last_error());
    assert_eq!(ConfigStore::new(&path).load(), full());
    // saving again replaces the file and leaves nothing beside it
    assert!(store.save(&Config::default()));
    assert_eq!(store.load(), Config::default());
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(store.path(), path);
}

#[test]
fn the_keys_in_the_file_are_the_documented_ones() {
    let doc: Value = serde_json::from_str(&render(&full())).unwrap();
    assert_eq!(doc["toneMap"]["mode"], "Filmic");
    assert_eq!(doc["toneMap"]["referenceWhiteNits"], 150.0);
    assert_eq!(doc["toneMap"]["highlightCompression"], 0.25);
    assert_eq!(doc["canvasColor"], "#01ABFF");
    for key in ["theme", "sortDescending", "showCheckerboard", "zoomSpeed", "hotkeys", "tools", "externalTools"] {
        assert!(doc.get(key).is_some(), "{key}");
    }
    let plain: Value = serde_json::from_str(&render(&Config::default())).unwrap();
    assert!(plain.get("canvasColor").is_none());
}

#[test]
fn a_broken_document_gives_the_defaults() {
    for text in ["", "{", "[1]", "null", "\"x\""] {
        assert_eq!(parse(text), Config::default(), "{text:?}");
    }
}

#[test]
fn a_bad_entry_keeps_its_default_and_leaves_its_neighbours() {
    let c = parse(
        r#"{"sortDescending": "yes", "showCheckerboard": false, "zoomSpeed": 1e999, "unknown": 1,
            "canvasColor": "red", "theme": "blue", "toneMap": {"mode": "reinhard", "exposure": 1e999, "saturation": 0.5},
            "hotkeys": {"a": "Ctrl++", "b": "", "c": 4, "d": "None", "e": "Alt+X"},
            "tools": {"a": 1, "b": [], "c": {"k": 1}, "d": {"k": 1e999}}, "externalTools": 7}"#,
    );
    let want = Config {
        show_checkerboard: false,
        tone_map: ToneOptions { operator: Operator::Reinhard, saturation: 0.5, ..ToneOptions::default() },
        hotkeys: [("d".into(), "None".into()), ("e".into(), "Alt+X".into())].into(),
        tools: [("c".into(), json!({ "k": 1 }))].into(),
        ..Config::default()
    };
    assert_eq!(c, want);
}

#[test]
fn theme_names_any_case() {
    for (name, theme) in [("system", ThemeChoice::System), ("LIGHT", ThemeChoice::Light), ("Dark", ThemeChoice::Dark)] {
        assert_eq!(parse(&format!(r#"{{"theme": "{name}"}}"#)).theme, theme);
    }
}

#[test]
fn mode_names_any_case_zoom_clamped_and_a_bom_accepted() {
    for (name, operator) in [("off", Operator::Off), ("reinhard", Operator::Reinhard), ("Filmic", Operator::Filmic), ("aces", Operator::Filmic)] {
        assert_eq!(parse(&format!(r#"{{"toneMap": {{"mode": "{name}"}}}}"#)).tone_map.operator, operator);
    }
    assert_eq!(parse("\u{feff}{\"zoomSpeed\": 100}").zoom_speed, ZOOM_SPEED_RANGE.1);
    assert_eq!(parse(r#"{"zoomSpeed": 0}"#).zoom_speed, ZOOM_SPEED_RANGE.0);
}

#[test]
fn colours_take_an_optional_hash() {
    assert_eq!(parse_color("#102030"), Some([16, 32, 48]));
    assert_eq!(parse_color("a0B0c0"), Some([160, 176, 192]));
    assert_eq!(color_to_hex([160, 176, 192]), "#A0B0C0");
    for bad in ["", "#", "#12", "#1234567", "+12345", "gggggg", "##102030", "ééé"] {
        assert_eq!(parse_color(bad), None, "{bad:?}");
    }
}

#[test]
fn external_tools_need_an_id_and_a_program() {
    let c = parse(
        r#"{"externalTools": [
            {"id": " gimp ", "executable": " g.exe "},
            {"id": "GIMP", "executable": "other.exe"},
            {"id": "", "executable": "x"},
            {"id": "x", "executable": "  "},
            {"executable": "x"},
            5,
            {"id": "p", "executable": "p.exe", "name": "Paint", "arguments": ""}
        ]}"#,
    );
    let tool = |id: &str, name: &str, executable: &str, arguments: &str| ExternalTool {
        id: id.into(),
        name: name.into(),
        executable: executable.into(),
        arguments: arguments.into(),
    };
    assert_eq!(c.external_tools, [tool("gimp", "gimp", "g.exe", "{file}"), tool("p", "Paint", "p.exe", "")]);
}

#[test]
fn a_missing_file_is_silent_and_an_unreadable_one_is_remembered() {
    let folder = Folder::new("load");
    let mut missing = ConfigStore::new(folder.0.join("config.json"));
    assert_eq!(missing.load(), Config::default());
    assert_eq!(missing.last_error(), None);
    // a folder cannot be read as a file
    let mut unreadable = ConfigStore::new(&folder.0);
    assert_eq!(unreadable.load(), Config::default());
    assert!(unreadable.last_error().is_some());
}

#[test]
fn a_failed_save_leaves_no_temporary_file() {
    let folder = Folder::new("fail");
    let target = folder.0.join("config.json");
    fs::create_dir(&target).unwrap();
    let mut store = ConfigStore::new(&target);
    assert!(!store.save(&Config::default()));
    assert!(store.last_error().is_some());
    assert_eq!(folder.files(), ["config.json"]);
}

#[test]
fn the_settings_folder_is_the_one_this_system_uses() {
    let root = if cfg!(windows) { "C:\\me" } else { "/home/me" };
    let only = |wanted: &'static str| move |name: &str| (name == wanted).then(|| root.into());
    let (variable, expected) = if cfg!(windows) {
        ("APPDATA", PathBuf::from(root))
    } else if cfg!(target_os = "macos") {
        ("HOME", Path::new(root).join("Library/Application Support"))
    } else {
        ("HOME", Path::new(root).join(".config"))
    };
    assert_eq!(user_config_dir(only(variable)), Some(expected));
    assert_eq!(user_config_dir(|_| None), None);
    assert_eq!(user_config_dir(|_| Some("relative".into())), None);
    if cfg!(all(unix, not(target_os = "macos"))) {
        assert_eq!(user_config_dir(only("XDG_CONFIG_HOME")), Some(PathBuf::from(root)));
    }
}

#[test]
fn the_marker_beside_the_program_keeps_the_settings_there() {
    let folder = Folder::new("portable");
    let elsewhere = Path::new("elsewhere");
    assert_eq!(resolve_config_dir(&folder.0, elsewhere).unwrap(), elsewhere);
    fs::write(folder.0.join(PORTABLE_MARKER), "").unwrap();
    assert_eq!(resolve_config_dir(&folder.0, elsewhere).unwrap(), folder.0);
    assert_eq!(folder.files(), [PORTABLE_MARKER]);
    // the probe cannot be made: as good as a folder without write access
    fs::create_dir(folder.0.join(format!(".ivprobe-{}", std::process::id()))).unwrap();
    assert!(resolve_config_dir(&folder.0, elsewhere).is_err());
}

#[test]
fn an_exposure_saved_by_an_older_version_is_dropped() {
    assert_eq!(parse(r#"{"toneMap": {"exposure": 2.0}}"#).tone_map.exposure, 0.0);
}
