use crate::Result;
use std::path::Path;

/// Platform "move to the recycle bin". An implementation must never fall back to deleting for good.
pub trait FileTrash: Send + Sync {
    fn trash(&self, path: &Path) -> Result<()>;
}
