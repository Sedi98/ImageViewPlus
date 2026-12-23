use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iv_sort::compare_names;

/// The viewable files next to an opened one, in natural name order. Wraps around at both ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderList {
    /// Shared: cloning the list is cheap, and a changed list is a different allocation.
    files: Arc<Vec<PathBuf>>,
    index: usize,
    descending: bool,
}

impl FolderList {
    /// List the folder of `opened`, keeping files whose extension (with its dot, any case)
    /// `supports`. `opened` is always part of the list, even when its extension is unknown.
    pub fn scan(opened: &Path, supports: impl Fn(&str) -> bool) -> io::Result<Self> {
        let dir = opened
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .filter(|p| p == opened || extension(p).is_some_and(|e| supports(&e)))
            .collect();
        if !files.iter().any(|p| p == opened) {
            files.push(opened.to_path_buf());
        }
        files.sort_by(|a, b| compare_names(&name(a), &name(b)));
        let index = files.iter().position(|p| p == opened).unwrap_or(0);
        Ok(Self { files: Arc::new(files), index, descending: false })
    }

    /// A list of just `path`, for when the folder cannot be read.
    pub fn single(path: &Path) -> Self {
        Self {
            files: Arc::new(vec![path.to_path_buf()]),
            index: 0,
            descending: false,
        }
    }

    /// Reverse (or restore) the order; the current file stays current.
    pub fn set_descending(&mut self, descending: bool) {
        if descending != self.descending {
            Arc::make_mut(&mut self.files).reverse();
            self.index = self.files.len() - 1 - self.index;
            self.descending = descending;
        }
    }

    pub fn files(&self) -> &Arc<Vec<PathBuf>> {
        &self.files
    }

    /// 0-based place of the current file in [`Self::files`].
    pub fn index(&self) -> usize {
        self.index
    }

    /// The path after `path` (wrapping); `None` when `path` is not listed.
    pub fn after(&self, path: &Path) -> Option<&Path> {
        let i = self.files.iter().position(|p| p == path)?;
        Some(&self.files[(i + 1) % self.files.len()])
    }

    pub fn current(&self) -> &Path {
        &self.files[self.index]
    }

    /// 1-based position and total, for "3 / 12".
    pub fn position(&self) -> (usize, usize) {
        (self.index + 1, self.files.len())
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The path after the current one (wrapping), without moving.
    pub fn peek_next(&self) -> &Path {
        &self.files[(self.index + 1) % self.files.len()]
    }

    /// The path before the current one (wrapping), without moving.
    pub fn peek_prev(&self) -> &Path {
        &self.files[(self.index + self.files.len() - 1) % self.files.len()]
    }

    /// Drop `path`. A removed current file is replaced by the one after it, or before it when it
    /// was last. `false` when that would leave the list empty; the list is then unchanged.
    pub fn remove(&mut self, path: &Path) -> bool {
        let Some(i) = self.files.iter().position(|p| p == path) else { return true };
        if self.files.len() == 1 {
            return false;
        }
        Arc::make_mut(&mut self.files).remove(i);
        if i < self.index || self.index == self.files.len() {
            self.index -= 1;
        }
        true
    }

    /// Make `path` current if it is in the list.
    pub fn select(&mut self, path: &Path) -> bool {
        match self.files.iter().position(|p| p == path) {
            Some(i) => {
                self.index = i;
                true
            }
            None => false,
        }
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn extension(p: &Path) -> Option<String> {
    p.extension().map(|e| format!(".{}", e.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_moves_to_the_next_file_or_the_previous_one_at_the_end() {
        let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(PathBuf::from).collect();
        let mut f = FolderList { files: Arc::new(files), index: 1, descending: false };
        assert!(f.remove(Path::new("b")));
        assert_eq!((f.current(), f.position()), (Path::new("c"), (2, 2)));
        assert!(f.remove(Path::new("c")));
        assert_eq!((f.current(), f.position()), (Path::new("a"), (1, 1)));
        assert!(!f.remove(Path::new("a")), "the last file cannot leave an empty list");
        assert!(f.remove(Path::new("zz")), "an unknown path changes nothing");
        assert_eq!(f.len(), 1);
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("iv-folder-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn touch(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, b"x").unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn images(ext: &str) -> bool {
        matches!(ext.to_ascii_lowercase().as_str(), ".png" | ".jpg")
    }

    #[test]
    fn lists_supported_files_in_natural_order() {
        let d = TempDir::new("order");
        d.touch("img10.png");
        let two = d.touch("img2.PNG");
        d.touch("img1.jpg");
        d.touch("notes.txt");
        let list = FolderList::scan(&two, images).unwrap();
        let names: Vec<_> = (0..list.len()).map(|i| name(&list.files[i])).collect();
        assert_eq!(names, ["img1.jpg", "img2.PNG", "img10.png"]);
        assert_eq!(list.position(), (2, 3));
        assert_eq!(list.current(), two);
    }

    #[test]
    fn next_and_prev_wrap_around() {
        let d = TempDir::new("wrap");
        let a = d.touch("a.png");
        let b = d.touch("b.png");
        let mut list = FolderList::scan(&a, images).unwrap();
        assert_eq!(list.peek_prev(), b, "before the first is the last");
        assert!(list.select(&b));
        assert_eq!(list.peek_next(), a, "after the last is the first");
        assert!(!list.select(&d.0.join("missing.png")));
    }

    #[test]
    fn opened_file_is_kept_even_with_an_unknown_extension() {
        let d = TempDir::new("odd");
        d.touch("a.png");
        let odd = d.touch("b.xyz");
        let list = FolderList::scan(&odd, images).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list.current(), odd);
    }

    #[test]
    fn descending_reverses_and_keeps_the_current_file() {
        let d = TempDir::new("desc");
        d.touch("a.png");
        let b = d.touch("b.png");
        d.touch("c.png");
        let mut list = FolderList::scan(&b, images).unwrap();
        list.set_descending(true);
        assert_eq!(list.current(), b);
        assert_eq!(name(list.peek_next()), "a.png");
        assert_eq!(name(list.peek_prev()), "c.png");
        list.set_descending(true); // no-op
        assert_eq!(list.current(), b);
        list.set_descending(false);
        assert_eq!(list.current(), b);
        assert_eq!(name(list.peek_next()), "c.png");
        assert_eq!(list.position(), (2, 3));
    }

    #[test]
    fn single_file_wraps_to_itself() {
        let d = TempDir::new("one");
        let a = d.touch("a.png");
        let list = FolderList::scan(&a, images).unwrap();
        assert_eq!(list.peek_next(), a);
        assert_eq!(list.peek_prev(), a);
    }

    #[test]
    fn unreadable_folder_is_an_error() {
        assert!(FolderList::scan(Path::new("Z:/definitely/not/here/a.png"), images).is_err());
    }
}
