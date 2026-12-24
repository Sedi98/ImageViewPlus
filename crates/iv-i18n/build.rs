//! Lists every `locales/*.json` in the program, English first: adding a language is adding a file.

use std::{env, fs, path::PathBuf};

fn main() {
    let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../../locales");
    println!("cargo:rerun-if-changed={}", folder.display());
    println!("cargo:rerun-if-changed=build.rs");
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .expect("the locales folder is readable")
        .map(|entry| entry.expect("a readable entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort_by_key(|path| (path.file_stem().is_none_or(|s| s != "en"), path.clone()));
    let mut table = String::from("const BUILT_IN: &[(&str, &str)] = &[\n");
    for path in files {
        let code = path.file_stem().and_then(|s| s.to_str()).expect("a UTF-8 file name").to_owned();
        let path = path.to_str().expect("a UTF-8 path").to_owned();
        table.push_str(&format!("    ({code:?}, include_str!({path:?})),\n"));
    }
    table.push_str("];\n");
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by cargo")).join("locales.rs");
    fs::write(out, table).expect("the build folder is writable");
}
