//! A fake of the package manifests: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::packages::{PackageFile, Packages};

/// The fake [`Packages`].
#[derive(Debug, Clone, Default)]
pub struct FakePackages {
    /// The manifests, in the order they are read.
    pub manifests: Vec<PackageFile>,
    /// The text of `installed.toml`; None is no file.
    pub installed: Option<String>,
}

impl Packages for FakePackages {
    fn manifests(&self) -> Result<Vec<PackageFile>, SystemError> {
        Ok(self.manifests.clone())
    }

    fn installed(&self) -> Result<Option<String>, SystemError> {
        Ok(self.installed.clone())
    }
}
