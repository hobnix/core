//! A fake of the package manifests: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::packages::{PackageFile, Packages, RepositoryFiles};

/// The fake [`Packages`].
#[derive(Debug, Clone, Default)]
pub struct FakePackages {
    /// The manifests, in the order they are read.
    pub manifests: Vec<PackageFile>,
    /// The text of `installed.toml`; None is no file.
    pub installed: Option<String>,
    /// The files that list the repositories.
    pub repositories: RepositoryFiles,
}

impl Packages for FakePackages {
    fn manifests(&self) -> Result<Vec<PackageFile>, SystemError> {
        Ok(self.manifests.clone())
    }

    fn installed(&self) -> Result<Option<String>, SystemError> {
        Ok(self.installed.clone())
    }

    fn repositories(&self) -> Result<RepositoryFiles, SystemError> {
        Ok(self.repositories.clone())
    }
}
