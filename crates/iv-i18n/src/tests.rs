use std::collections::BTreeSet;
use std::path::PathBuf;

use super::*;

fn placeholders(text: &str) -> Vec<&str> {
    let mut found: Vec<&str> = text.split('{').skip(1).filter_map(|p| p.split_once('}').map(|p| p.0)).collect();
    found.sort_unstable();
    found
}

#[test]
fn english_is_the_first_built_in_language() {
    assert_eq!(BUILT_IN[0].0, "en");
}

#[test]
fn every_language_has_the_english_keys_and_placeholders() {
    let english = parse(BUILT_IN[0].1, "en");
    for (code, text) in BUILT_IN {
        let strings = parse(text, code);
        let keys = |s: &Strings| s.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(keys(&strings), keys(&english), "keys of {code}.json differ from en.json");
        for (key, value) in &strings {
            assert!(!value.trim().is_empty(), "{code}: {key} is empty");
            assert_eq!(placeholders(value), placeholders(&english[key]), "{code}: {key}");
        }
    }
}

/// Every literal in the workspace that looks like a key is one of `en.json`, and every text of
/// `en.json` is used: keys live in tables too, not only in `t("...")`.
#[test]
fn the_source_and_english_name_the_same_keys() {
    fn sources(folder: PathBuf, into: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(path, into);
            } else if path.extension().is_some_and(|e| e == "rs") {
                into.push(path);
            }
        }
    }
    let english = parse(BUILT_IN[0].1, "en");
    let groups: BTreeSet<&str> = english.keys().filter_map(|k| k.split_once('.')).map(|k| k.0).collect();
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let folder = entry.unwrap().path();
        if !folder.ends_with("iv-i18n") {
            sources(folder.join("src"), &mut files);
        }
    }
    let mut used = BTreeSet::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        for literal in source.split('"') {
            let Some((group, name)) = literal.split_once('.') else { continue };
            let shaped = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
            if shaped && groups.contains(group) {
                assert!(english.contains_key(literal), "{}: {literal}", file.display());
                used.insert(literal.to_owned());
            }
        }
    }
    let unused: Vec<&String> = english.keys().filter(|k| !used.contains(*k)).collect();
    assert!(unused.is_empty(), "texts nothing asks for: {unused:?}");
}

#[test]
fn tags_choose_the_language() {
    let chosen = |tags: &[&str]| Catalog::load(&tags.iter().map(|t| t.to_string()).collect::<Vec<_>>(), None).code;
    for (tag, code) in [
        ("az-Latn-AZ", "az"),
        ("de_AT.UTF-8", "de"),
        ("pt-BR", "pt"),
        ("zh-CN", "zh-CN"),
        ("zh-SG", "zh-CN"),
        ("zh-Hant-HK", "zh-TW"),
        ("zh_TW", "zh-TW"),
        ("in-ID", "id"),
        ("sw-KE", "en"),
        ("C", "en"),
    ] {
        assert_eq!(chosen(&[tag]), code, "{tag}");
    }
    assert_eq!(chosen(&["sw", "tr-TR", "de"]), "tr");
    assert_eq!(chosen(&["en-GB", "de"]), "en");
}

#[test]
fn a_users_files_change_texts_and_add_languages() {
    let dir = std::env::temp_dir().join(format!("iv-i18n-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sv.json"), "\u{feff}{\"common.cancel\": \"Avbryt\"}").unwrap();
    std::fs::write(dir.join("de.json"), "{\"common.cancel\": \"Stopp\"}").unwrap();
    std::fs::write(dir.join("fr.json"), "not json").unwrap();
    let load = |tag: &str| Catalog::load(&[tag.to_owned()], Some(&dir));
    let swedish = load("sv-SE");
    assert_eq!((swedish.code.as_str(), swedish.chosen["common.cancel"].as_str()), ("sv", "Avbryt"));
    let german = load("de-DE");
    assert_eq!(german.chosen["common.cancel"], "Stopp");
    assert!(german.chosen.len() > 1, "the other texts stay German");
    assert!(!load("fr").chosen.is_empty(), "a broken file leaves the built-in texts");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn values_are_filled_in_once() {
    assert_eq!(fill("{a} of {b} {c}", &[("a", &"{b}"), ("b", &2)]), "{b} of 2 {c}");
    assert_eq!(t("A4"), "A4");
}
