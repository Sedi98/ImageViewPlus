//! Interface language: picks the system's language and looks up translated texts. No UI types.
//!
//! The texts live in `locales/<code>.json` (flat `"key": "text"` objects, `{name}` marks a value
//! filled in at run time). Adding or editing a language needs no code change:
//!
//! * every file in `locales/` is embedded at build time (`build.rs` lists them);
//! * without rebuilding, a file in the `locales` folder beside `config.json` is read at start-up
//!   and wins over the built-in text. It may hold only the keys that changed, and a new file (say
//!   `sv.json`) adds a language;
//! * `IMAGEVIEWPLUS_LANG=de` forces a language, whatever the system uses.
//!
//! Anything missing falls back to English, then to the key itself. Until [`init`] is called the
//! language is English, so tests do not follow the machine they run on.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

const FALLBACK: &str = "en";

/// Environment variable that forces the language (for testing a translation, or by choice).
pub const LANG_ENV: &str = "IMAGEVIEWPLUS_LANG";

type Strings = HashMap<String, String>;

/// The texts of the chosen language, over the English ones.
struct Catalog {
    code: String,
    chosen: Strings,
    english: Strings,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| Catalog::load(&[], None))
}

/// Choose the language from the system (or [`LANG_ENV`]); `user_dir` holds the user's own files.
/// Call once, before the first text is asked for.
pub fn init(user_dir: Option<&Path>) {
    let tags = match std::env::var(LANG_ENV) {
        Ok(tag) if !tag.trim().is_empty() => vec![tag],
        _ => sys_locale::get_locales().collect(),
    };
    // a second call changes nothing: texts already on screen stay in their language
    let _ = CATALOG.set(Catalog::load(&tags, user_dir));
}

/// The code of the interface language, such as "az" or "zh-CN".
pub fn language() -> &'static str {
    &catalog().code
}

/// The text for `key` in the interface language; a key no file has is returned as it is.
pub fn t(key: &str) -> &'static str {
    let catalog = catalog();
    catalog.chosen.get(key).or_else(|| catalog.english.get(key)).map_or_else(|| intern(key), String::as_str)
}

/// The text for `key` with every `{name}` replaced by its value from `args`.
pub fn tf(key: &str, args: &[(&str, &dyn Display)]) -> String {
    fill(t(key), args)
}

/// Keeps one copy of each unknown key: names such as "A4" or "PNG" need no translation.
fn intern(key: &str) -> &'static str {
    static KEPT: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut kept = KEPT.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&known) = kept.get(key) {
        return known;
    }
    let leaked: &'static str = Box::leak(key.to_owned().into_boxed_str());
    kept.insert(leaked);
    leaked
}

/// One pass, so a value that itself holds braces (a file name) is left alone.
fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        text.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = rest.find('}').and_then(|end| args.iter().find(|a| a.0 == &rest[1..end]).map(|a| (a.1, end)));
        match value {
            Some((value, end)) => {
                text.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            None => {
                text.push('{');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    text
}

impl Catalog {
    /// The first of the system's `tags` (most preferred first) that a built-in language or a file
    /// in `user_dir` covers; English if none does.
    fn load(tags: &[String], user_dir: Option<&Path>) -> Self {
        let english = parse(built_in(FALLBACK).unwrap_or("{}"), FALLBACK);
        for tag in tags.iter().map(String::as_str).chain([FALLBACK]) {
            let codes = codes_for(tag);
            // most specific first
            let found = codes.iter().find_map(|code| {
                BUILT_IN.iter().find(|(known, _)| known.eq_ignore_ascii_case(code))
            });
            let found = found.or_else(|| regional_variant(tag));
            let user: Vec<(&String, Strings)> = user_dir
                .into_iter()
                .flat_map(|dir| codes.iter().filter_map(move |code| Some((code, read_user_file(&dir.join(format!("{code}.json")))?))))
                .collect();
            let Some(code) = found.map(|f| f.0.to_owned()).or_else(|| user.first().map(|u| u.0.clone())) else {
                continue;
            };
            let mut chosen = found.map(|f| parse(f.1, f.0)).unwrap_or_default();
            // least specific first, so `de-AT.json` wins over `de.json`
            for (_, strings) in user.into_iter().rev() {
                chosen.extend(strings);
            }
            return Self { code, chosen, english };
        }
        Self { code: FALLBACK.to_owned(), chosen: Strings::new(), english }
    }
}

fn built_in(code: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(known, _)| *known == code).map(|(_, text)| *text)
}

/// Only regional files exist for the language (`pt-BR.json` for a `pt-PT` system): take the first.
/// Chinese is left out, as its two scripts do not stand in for each other.
fn regional_variant(tag: &str) -> Option<&'static (&'static str, &'static str)> {
    let language = split(tag).0;
    if language == "zh" {
        return None;
    }
    BUILT_IN.iter().find(|(code, _)| code.split('-').next().is_some_and(|l| l.eq_ignore_ascii_case(&language)))
}

/// Parse a locale file; a broken file is reported and treated as empty.
fn parse(text: &str, origin: &str) -> Strings {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str::<HashMap<String, serde_json::Value>>(text) {
        Ok(map) => map
            .into_iter()
            // keys starting with `_` are notes for translators, and non-text values are ignored
            .filter(|(key, _)| !key.starts_with('_'))
            .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
            .collect(),
        Err(error) => {
            eprintln!("imageviewplus: bad translation file {origin}: {error}");
            Strings::new()
        }
    }
}

/// `None` when there is no such file.
fn read_user_file(path: &Path) -> Option<Strings> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(parse(&text, &path.display().to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            eprintln!("imageviewplus: cannot read {}: {error}", path.display());
            None
        }
    }
}

/// Split a locale tag such as `zh_Hant_TW.UTF-8`, `az-Latn-AZ` or `pt-BR` into lower-case
/// `(language, script, region)`. Encoding and modifier suffixes are dropped.
fn split(tag: &str) -> (String, Option<String>, Option<String>) {
    let tag = tag.trim().split(['.', '@']).next().unwrap_or_default();
    let mut parts = tag.split(['-', '_']).filter(|part| !part.is_empty());
    let mut language = parts.next().unwrap_or_default().to_ascii_lowercase();
    // Windows and some Unix systems still report the old code for Indonesian
    if language == "in" {
        language = "id".to_owned();
    }
    let (mut script, mut region) = (None, None);
    for part in parts {
        match part.len() {
            4 if part.chars().all(|c| c.is_ascii_alphabetic()) => script = Some(part.to_ascii_lowercase()),
            2 | 3 if region.is_none() && part.chars().all(|c| c.is_ascii_alphanumeric()) => {
                region = Some(part.to_ascii_lowercase());
            }
            _ => {}
        }
    }
    (language, script, region)
}

/// The file names (without `.json`) that serve `tag`, most specific first: `de-AT`, `de`.
fn codes_for(tag: &str) -> Vec<String> {
    let (language, script, region) = split(tag);
    if language.is_empty() || !language.chars().all(|c| c.is_ascii_alphabetic()) {
        return Vec::new();
    }
    let mut codes = Vec::new();
    if let Some(region) = &region {
        codes.push(format!("{language}-{}", region.to_ascii_uppercase()));
    }
    if let Some(script) = &script {
        let mut script = script.clone();
        script[..1].make_ascii_uppercase();
        codes.push(format!("{language}-{script}"));
    }
    codes.push(language.clone());
    // Chinese is chosen by script, or by region when the tag has none
    if language == "zh" {
        let traditional = match (script.as_deref(), region.as_deref()) {
            (Some(script), _) => script == "hant",
            (None, region) => matches!(region, Some("tw" | "hk" | "mo")),
        };
        codes.push(if traditional { "zh-TW" } else { "zh-CN" }.to_owned());
    }
    codes
}

#[cfg(test)]
mod tests;
