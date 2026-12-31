//! A fake of the package manifests: what a test puts in is what it gets.

use crate::system::docker_state::TokenFile;
use crate::system::error::SystemError;
use crate::system::packages::{ApiLevels, InstalledCopy, PackageFile, Packages, RepositoryFiles};
use std::collections::BTreeMap;

/// The fake [`Packages`].
#[derive(Debug, Clone, Default)]
pub struct FakePackages {
    /// The manifests, in the order they are read.
    pub manifests: Vec<PackageFile>,
    /// The text of `installed.toml`; None is no file.
    pub installed: Option<String>,
    /// The text of `pkg-index-state`; None is no file.
    pub index_state: Option<String>,
    /// The files that list the repositories.
    pub repositories: RepositoryFiles,
    /// The levels; the core is at 11 and the Nix interface at 1 unless a test says otherwise.
    pub levels: Option<ApiLevels>,
    /// What is in `current/`, in name order.
    pub copies: Vec<InstalledCopy>,
    /// The key files that are there, by path; any other path is absent.
    pub key_files: BTreeMap<String, TokenFile>,
    /// The service records, by package.
    pub service_records: BTreeMap<String, String>,
}

impl Packages for FakePackages {
    fn manifests(&self) -> Result<Vec<PackageFile>, SystemError> {
        Ok(self.manifests.clone())
    }

    fn key_file(&self, path: &str) -> TokenFile {
        self.key_files
            .get(path)
            .copied()
            .unwrap_or(TokenFile::Absent)
    }

    fn service_record(&self, package: &str) -> Option<String> {
        self.service_records.get(package).cloned()
    }

    fn installed(&self) -> Result<Option<String>, SystemError> {
        Ok(self.installed.clone())
    }

    fn index_state(&self) -> Result<Option<String>, SystemError> {
        Ok(self.index_state.clone())
    }

    fn api_levels(&self) -> Result<ApiLevels, SystemError> {
        Ok(self.levels.unwrap_or(ApiLevels { core: 11, nix: 1 }))
    }

    fn copies(&self) -> Result<Vec<InstalledCopy>, SystemError> {
        Ok(self.copies.clone())
    }

    fn repositories(&self) -> Result<RepositoryFiles, SystemError> {
        Ok(self.repositories.clone())
    }
}
