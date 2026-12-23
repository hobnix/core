//! A fake of the facts that tell where the pools are: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::pool_layout::PoolLayout;

/// The fake [`PoolLayout`].
#[derive(Debug, Clone, Default)]
pub struct FakePoolLayout {
    /// The first line of the old file with the kind of the bulk pool.
    pub bulk_type_line: Option<String>,
    /// `HS_POOLS_ROOT`.
    pub root: String,
    /// `HS_BULK`.
    pub bulk_view: Option<String>,
    /// `HS_FAST`.
    pub fast_view: Option<String>,
    /// The paths that are folders.
    pub folders: Vec<String>,
}

impl PoolLayout for FakePoolLayout {
    fn bulk_type_file_line(&self) -> Result<Option<String>, SystemError> {
        Ok(self.bulk_type_line.clone())
    }

    fn pools_root(&self) -> Result<String, SystemError> {
        Ok(self.root.clone())
    }

    fn bulk_view_override(&self) -> Result<Option<String>, SystemError> {
        Ok(self.bulk_view.clone())
    }

    fn fast_view_override(&self) -> Result<Option<String>, SystemError> {
        Ok(self.fast_view.clone())
    }

    fn is_folder(&self, path: &str) -> Result<bool, SystemError> {
        Ok(self.folders.iter().any(|folder| folder == path))
    }
}
