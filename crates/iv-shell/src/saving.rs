//! Saved files on disk: what to call them and how to write them without ever leaving half a file.
//! GPU-free.
use iv_i18n::t;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Suggested file name for saving image `name`: its stem, `mark`, `extension`, nothing a file
/// system rejects. It never names `source`, the file the picture came from: accepting the
/// suggestion must not re-encode the original.
pub fn save_file_name(name: &str, mark: &str, extension: &str, source: Option<&Path>) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let clean: String = stem.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.');
    let stem = if clean.is_empty() { "image" } else { clean };
    let suggested = format!("{stem}{mark}.{extension}");
    let is_source = source.is_some_and(|source| {
        source.file_name().is_some_and(|own| same_file(Path::new(own), Path::new(&suggested)))
    });
    if is_source { format!("{stem}{mark} ({}).{extension}", t("save.mark_copy")) } else { suggested }
}

/// Whether two paths name the same file, as far as letter case goes (Windows ignores it).
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Put `bytes` at `path`: written beside it first, then renamed over it, so that a failure leaves
/// what was there untouched. A read-only file is not replaced.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    // through a link, to the file it names
    let linked = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    let path = if linked { fs::canonicalize(path).map_err(|e| e.to_string())? } else { path.to_path_buf() };
    if fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(t("save.read_only").to_owned());
    }
    // no image extension, so the folder list never shows it
    let name = format!(".iv-save-{}-{}.tmp", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
    let temp: PathBuf = path.with_file_name(name);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|e| e.to_string())?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| fs::rename(&temp, &path)).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_name_is_the_stem_with_the_extension() {
        let png = |name| save_file_name(name, "", "png", None);
        assert_eq!(png("photo (cropped)"), "photo (cropped).png");
        assert_eq!(png("a.b.jpg"), "a.b.png");
        assert_eq!(png("x:y?.gif"), "x_y_.png");
        assert_eq!(png(""), "image.png");
        assert_eq!(save_file_name("a.png", " (edited)", "jpg", None), "a (edited).jpg");
    }

    #[test]
    fn the_suggestion_is_never_the_source_itself() {
        let source = Path::new("dir/Photo.JPG");
        assert_eq!(save_file_name("Photo.JPG", "", "jpg", Some(source)), "Photo (copy).jpg");
        assert_eq!(save_file_name("Photo.JPG", "", "png", Some(source)), "Photo.png");
    }

    #[test]
    fn a_write_replaces_the_file_or_leaves_it_alone() {
        let dir = std::env::temp_dir().join(format!("iv-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.png");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");

        let mut locked = fs::metadata(&file).unwrap().permissions();
        locked.set_readonly(true);
        fs::set_permissions(&file, locked.clone()).unwrap();
        assert!(write_atomic(&file, b"three").unwrap_err().contains("read-only"));
        assert_eq!(fs::read(&file).unwrap(), b"two");
        // a folder of that name cannot be replaced: the temporary file must not stay
        fs::create_dir(dir.join("folder.png")).unwrap();
        assert!(write_atomic(&dir.join("folder.png"), b"x").is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);

        #[allow(clippy::permissions_set_readonly_false)]
        locked.set_readonly(false);
        fs::set_permissions(&file, locked).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
