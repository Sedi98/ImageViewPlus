//! The operating system's recycle bin. Where an item cannot be recycled (no bin on the drive, too
//! large) this fails; it never removes the file permanently.

use iv_core::{Error, FileTrash, Result};
use std::path::Path;

#[derive(Debug, Default, Clone, Copy)]
pub struct RecycleBin;

impl FileTrash for RecycleBin {
    fn trash(&self, path: &Path) -> Result<()> {
        trash::delete(path).map_err(|e| Error::Other(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // success would leave a file in the user's recycle bin, so only the failure is tested here
    #[test]
    fn a_missing_file_is_an_error() {
        assert!(RecycleBin.trash(Path::new("no-such-file-iv-trash.png")).is_err());
    }
}
