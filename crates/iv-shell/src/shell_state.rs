/// What the file on screen is, as far as the disk says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// The extension in capitals, such as "JPG".
    pub format: String,
    pub bytes: u64,
}

impl FileInfo {
    pub fn new(path: &std::path::Path, bytes: u64) -> Self {
        let format = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        Self { format, bytes }
    }

    /// "512 B", "53.8 KB", "1.2 MB": 1024-based, as Explorer counts.
    pub fn size_text(&self) -> String {
        if self.bytes < 1024 {
            return format!("{} B", self.bytes);
        }
        let mut value = self.bytes as f64 / 1024.0;
        let mut unit = "KB";
        for next in ["MB", "GB"] {
            if value < 1024.0 {
                break;
            }
            value /= 1024.0;
            unit = next;
        }
        format!("{value:.1} {unit}")
    }
}

/// One piece of the bottom bar's text; a narrow window leaves the less telling ones out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPart {
    Format(String),
    Dimensions(String),
    FileSize(String),
    /// Place in the folder, "2 / 5".
    Position(String),
    Frame(String),
    /// An error, a load in progress, a note or "No image".
    Message(String),
}

/// What the window shows. GPU-free so it is testable without a window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShellState {
    file_name: Option<String>,
    size: Option<(u32, u32)>,
    file: Option<FileInfo>,
    position: Option<(usize, usize)>,
    /// 1-based frame and frame count of an animation.
    frame: Option<(usize, usize)>,
    loading: bool,
    error: Option<String>,
    /// A short note such as "Copied #FF0000"; the next load or image replaces it.
    notice: Option<String>,
}

impl ShellState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.file_name.is_none()
    }

    pub fn file_name(&self) -> Option<&str> {
        self.file_name.as_deref()
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        self.size
    }

    pub fn set_image(&mut self, file_name: impl Into<String>, width: u32, height: u32) {
        self.file_name = Some(file_name.into());
        self.size = Some((width, height));
        // a crop or a resize is no longer the file it came from
        self.file = None;
        self.frame = None;
        self.loading = false;
        self.error = None;
        self.notice = None;
    }

    /// Call after `set_image`, which forgets the previous file.
    pub fn set_file(&mut self, file: FileInfo) {
        self.file = Some(file);
    }

    pub fn file(&self) -> Option<&FileInfo> {
        self.file.as_ref()
    }

    pub fn set_notice(&mut self, text: impl Into<String>) {
        self.notice = Some(text.into());
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// 1-based place in the folder and the folder's size.
    pub fn set_position(&mut self, position: Option<(usize, usize)>) {
        self.position = position;
    }

    pub fn set_frame(&mut self, frame: Option<(usize, usize)>) {
        self.frame = frame;
    }

    /// A load started. The shown image stays until the new one is ready.
    pub fn set_loading(&mut self) {
        self.loading = true;
        self.error = None;
        self.notice = None;
    }

    /// A load failed. The previous image stays on screen.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.loading = false;
        self.error = Some(message.into());
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Window title: file name plus app name, or just the app name.
    pub fn title(&self) -> String {
        match &self.file_name {
            Some(name) => format!("{name} - ImageViewPlus"),
            None => "ImageViewPlus".to_owned(),
        }
    }

    /// The bottom bar's text, in the order shown. An error or a load replaces everything.
    pub fn parts(&self) -> Vec<StatusPart> {
        use StatusPart as P;
        if let Some(e) = &self.error {
            return vec![P::Message(tf("status.cannot_open", &[("error", e)]))];
        }
        if self.loading {
            return vec![P::Message(t("status.loading").to_owned())];
        }
        let mut parts = Vec::new();
        match self.size {
            Some((w, h)) => {
                let format = self.file.as_ref().filter(|f| !f.format.is_empty());
                parts.extend(format.map(|f| P::Format(f.format.clone())));
                parts.push(P::Dimensions(format!("{w} x {h}")));
                parts.extend(self.file.as_ref().map(|f| P::FileSize(f.size_text())));
                parts.extend(self.position.map(|(i, n)| P::Position(format!("{i} / {n}"))));
            }
            None => parts.push(P::Message(t("common.no_image").to_owned())),
        }
        parts.extend(self.frame.map(|(i, n)| P::Frame(tf("status.frame", &[("index", &i), ("total", &n)]))));
        parts.extend(self.notice.clone().map(P::Message));
        parts
    }

    /// The changing part of the status in one line: place, dimensions, frame and notes. The
    /// file's format and size are left to [`Self::parts`].
    pub fn status(&self) -> String {
        use StatusPart as P;
        let mut parts = self.parts();
        parts.retain(|p| !matches!(p, P::Format(_) | P::FileSize(_)));
        // the place in the folder reads first here
        parts.sort_by_key(|p| !matches!(p, P::Position(_)));
        parts
            .into_iter()
            .map(|p| match p {
                P::Format(t) | P::Dimensions(t) | P::FileSize(t) | P::Position(t) | P::Frame(t) | P::Message(t) => t,
            })
            .collect::<Vec<_>>()
            .join("  -  ")
    }
}

use iv_i18n::{t, tf};
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_is_appended_and_cleared_by_the_next_image() {
        let mut s = ShellState::new();
        s.set_image("a.png", 2, 1);
        s.set_notice("Copied #FF0000");
        assert_eq!(s.status(), "2 x 1  -  Copied #FF0000");
        s.set_image("b.png", 3, 1);
        assert_eq!(s.status(), "3 x 1");
    }

    #[test]
    fn empty_state_has_app_title_and_no_image_status() {
        let s = ShellState::new();
        assert!(s.is_empty());
        assert_eq!(s.title(), "ImageViewPlus");
        assert_eq!(s.status(), "No image");
    }

    #[test]
    fn image_sets_title_and_size() {
        let mut s = ShellState::new();
        s.set_image("a.png", 640, 480);
        assert_eq!(s.title(), "a.png - ImageViewPlus");
        assert_eq!(s.status(), "640 x 480");
        assert_eq!(s.size(), Some((640, 480)));
    }

    #[test]
    fn status_shows_position_loading_and_errors() {
        let mut s = ShellState::new();
        s.set_image("a.png", 640, 480);
        s.set_position(Some((2, 5)));
        assert_eq!(s.status(), "2 / 5  -  640 x 480");
        s.set_loading();
        assert_eq!(s.status(), "Loading...");
        s.set_error("corrupt");
        assert_eq!(s.status(), "Cannot open: corrupt");
        assert_eq!(s.title(), "a.png - ImageViewPlus", "the old image stays");
        s.set_image("b.png", 1, 1);
        assert!(s.error().is_none() && !s.is_loading());
    }

    #[test]
    fn an_animation_shows_its_frame_until_the_next_image() {
        let mut s = ShellState::new();
        s.set_image("a.gif", 2, 1);
        s.set_frame(Some((3, 12)));
        s.set_notice("Saved");
        assert_eq!(s.status(), "2 x 1  -  frame 3/12  -  Saved");
        s.set_image("b.png", 2, 1);
        assert_eq!(s.status(), "2 x 1");
    }

    #[test]
    fn the_bar_reads_format_dimensions_size_and_the_next_image_forgets_the_file() {
        use StatusPart as P;
        let mut s = ShellState::new();
        s.set_image("a.jpg", 1024, 768);
        s.set_file(FileInfo::new(std::path::Path::new("x/a.jpg"), 55_091));
        s.set_position(Some((2, 5)));
        assert_eq!(
            s.parts(),
            [P::Format("JPG".into()), P::Dimensions("1024 x 768".into()), P::FileSize("53.8 KB".into()), P::Position("2 / 5".into())]
        );
        s.set_image("a.jpg (cropped)", 10, 10);
        assert!(s.file().is_none());
        assert!(!s.parts().iter().any(|p| matches!(p, P::Format(_) | P::FileSize(_))));
    }

    #[test]
    fn file_sizes_step_through_the_units() {
        let size = |bytes| FileInfo { format: String::new(), bytes }.size_text();
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.0 KB");
        assert_eq!(size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn clear_returns_to_empty() {
        let mut s = ShellState::new();
        s.set_image("a.png", 1, 1);
        s.clear();
        assert_eq!(s, ShellState::new());
    }
}
