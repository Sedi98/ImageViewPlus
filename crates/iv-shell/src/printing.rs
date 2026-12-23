//! A print job on the shell's side: the preview, the PDF, its file name and the old files left
//! for the PDF program. GPU-free.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use iv_core::{Error, PixelBuffer, Result};
use iv_pdf::{PdfPage, write_pdf};
use iv_print::{Plan, PrintSettings, plan};
use iv_print_render::render_sheet;

/// The system's printing: Windows' own, CUPS everywhere else.
#[cfg(windows)]
pub(crate) type SystemPrinter = iv_print_win::WindowsPrintProvider;
#[cfg(not(windows))]
pub(crate) type SystemPrinter = iv_print_cups::CupsPrintProvider;

const OUTPUT_DPI: f32 = 300.0;
const PREVIEW_DPI: f32 = 40.0;
/// How long a file handed to the PDF program is left alone.
pub(crate) const PRINT_FILE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

fn planned(settings: &PrintSettings, image: &PixelBuffer) -> Result<Plan> {
    plan(settings, (image.width(), image.height())).map_err(|e| Error::Other(e.to_string()))
}

/// The first selected sheet, small.
pub(crate) fn render_preview(settings: &PrintSettings, image: &PixelBuffer, name: &str) -> Result<PixelBuffer> {
    render_sheet(&planned(settings, image)?, 0, image, name, PREVIEW_DPI)
}

pub(crate) fn build_pdf(settings: &PrintSettings, image: &PixelBuffer, name: &str) -> Result<Vec<u8>> {
    let plan = planned(settings, image)?;
    // equal sheets are drawn once
    let mut drawn: Vec<(usize, PixelBuffer)> = Vec::new();
    let mut order = Vec::with_capacity(plan.sheets.len());
    for (i, sheet) in plan.sheets.iter().enumerate() {
        let at = match drawn.iter().position(|(first, _)| plan.sheets[*first] == *sheet) {
            Some(at) => at,
            None => {
                drawn.push((i, render_sheet(&plan, i, image, name, OUTPUT_DPI)?));
                drawn.len() - 1
            }
        };
        order.push(at);
    }
    let (width_pt, height_pt) = plan.page;
    let pages: Vec<PdfPage<'_>> = order.into_iter().map(|at| PdfPage { width_pt, height_pt, image: &drawn[at].1 }).collect();
    write_pdf(&pages)
}

/// `<stem of the picture's name>.pdf`, usable as a Windows file name.
pub(crate) fn pdf_file_name(name: &str) -> String {
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    let safe: String = stem
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let safe = safe.trim_matches([' ', '.']);
    if safe.is_empty() { "image.pdf".to_owned() } else { format!("{safe}.pdf") }
}

/// The folder for the files handed to the printer, made if it is not there. On Windows the
/// temporary folder is the user's own.
#[cfg(windows)]
pub(crate) fn print_folder() -> std::io::Result<PathBuf> {
    let folder = std::env::temp_dir().join("ImageViewPlus-print");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// `/tmp` is everyone's, so the files go to the session's runtime folder, else the user's cache.
#[cfg(unix)]
pub(crate) fn print_folder() -> std::io::Result<PathBuf> {
    let set = |name| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
    let base = set("XDG_RUNTIME_DIR")
        .or_else(|| set("HOME").map(|home| home.join(".cache")))
        .ok_or_else(|| std::io::Error::other("neither XDG_RUNTIME_DIR nor HOME is set"))?;
    let folder = base.join("ImageViewPlus-print");
    private_folder(&folder)?;
    Ok(folder)
}

#[cfg(unix)]
fn private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    // one that was there already keeps its own mode
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// Remove the `.pdf` files in `folder` last written more than `age` ago. Best effort.
pub(crate) fn purge_old_pdfs(folder: &Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let old = entry
            .metadata()
            .ok()
            .filter(std::fs::Metadata::is_file)
            .and_then(|m| m.modified().ok())
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|since| since > age);
        if is_pdf && old {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    #[test]
    fn file_names() {
        for (name, want) in [
            ("photo.jpg", "photo.pdf"),
            ("a.b.png", "a.b.pdf"),
            ("noext", "noext.pdf"),
            ("a<b>:c?.png", "a_b__c_.pdf"),
            (".hidden", "hidden.pdf"),
            ("...", "image.pdf"),
            ("", "image.pdf"),
        ] {
            assert_eq!(pdf_file_name(name), want, "{name:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_print_folder_is_the_user_s_alone() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("iv-private-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        for folder in [dir.clone(), dir.join("new")] {
            private_folder(&folder).unwrap();
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_old_pdf_files_are_purged() {
        let dir = std::env::temp_dir().join(format!("iv-purge-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.pdf")).unwrap();
        let day = PRINT_FILE_TTL;
        let write = |name: &str, age: Duration| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
        };
        write("old.pdf", day * 2);
        write("OLD2.PDF", day * 2);
        write("new.pdf", Duration::ZERO);
        write("old.txt", day * 2);
        purge_old_pdfs(&dir, day);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, ["folder.pdf", "new.pdf", "old.txt"]);
    }

    #[test]
    fn a_pdf_has_a_page_for_each_selected_sheet_and_draws_equal_ones_once() {
        let image = PixelBuffer::new(30, 20, PixelFormat::Rgba8, vec![90; 30 * 20 * 4]).unwrap();
        let settings = PrintSettings { copies: 3, ..Default::default() };
        let pdf = build_pdf(&settings, &image, "a.png").unwrap();
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 3"));
        assert_eq!(text.matches("/Subtype /Image").count(), 1);
        let none = PrintSettings { sheets: "9".into(), ..settings };
        assert!(build_pdf(&none, &image, "a.png").unwrap_err().to_string().contains("page range"));
    }
}
