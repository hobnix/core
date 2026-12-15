//! A fake of the parts of the machine: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::parts::{PartFolder, Parts};

/// The fake [`Parts`].
#[derive(Debug, Clone, Default)]
pub struct FakeParts {
    /// The folders, the first root first.
    pub folders: Vec<PartFolder>,
    /// The text of the file of the capabilities the system was built with; None is no file.
    pub built: Option<String>,
}

impl Parts for FakeParts {
    fn folders(&self) -> Result<Vec<PartFolder>, SystemError> {
        Ok(self.folders.clone())
    }

    fn built_capabilities(&self) -> Result<Option<String>, SystemError> {
        Ok(self.built.clone())
    }
}
