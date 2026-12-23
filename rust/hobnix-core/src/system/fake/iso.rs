//! A fake of the ISO library: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::iso::{Iso, IsoImage};
use std::path::PathBuf;

/// The fake [`Iso`].
#[derive(Debug, Clone, Default)]
pub struct FakeIso {
    /// The folder of the library.
    pub dir: PathBuf,
    /// The images.
    pub images: Vec<IsoImage>,
}

impl Iso for FakeIso {
    fn dir(&self) -> Result<PathBuf, SystemError> {
        Ok(self.dir.clone())
    }

    fn images(&self) -> Result<Vec<IsoImage>, SystemError> {
        Ok(self.images.clone())
    }
}
