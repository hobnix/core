//! A fake of the writes of a package install: what was asked for is in [`Changes`].

use super::Changes;
use crate::system::error::SystemError;
use crate::system::package_store::{PackageRecord, PackageStore};
use std::path::PathBuf;

/// The fake [`PackageStore`].
#[derive(Debug, Clone, Default)]
pub struct FakePackageStore {
    /// The repository of the installed copy.
    pub installed_from: Option<String>,
    /// The calls that change something.
    pub changes: Changes,
    /// Whether a repository may be added from a local path.
    pub allows_local: bool,
    /// The manifest of the installed copy.
    pub manifest: Option<String>,
}

impl PackageStore for FakePackageStore {
    fn installed_from(&self, _name: &str) -> Result<Option<String>, SystemError> {
        Ok(self.installed_from.clone())
    }

    fn staging_folder(&self, name: &str) -> PathBuf {
        PathBuf::from("/fake/current").join(format!(".new-{name}"))
    }

    fn current_folder(&self) -> PathBuf {
        PathBuf::from("/fake/current")
    }

    fn clear_staging(&self, name: &str) -> Result<(), SystemError> {
        self.changes.record(format!("clear_staging {name}"));
        Ok(())
    }

    fn put_in_place(&self, name: &str, record: &PackageRecord) -> Result<bool, SystemError> {
        self.changes.record(format!(
            "put_in_place {name} {} {} {} {}",
            record.version, record.repository, record.commit, record.tag
        ));
        Ok(true)
    }

    fn write_events(&self, name: &str, text: Option<&str>) -> Result<(), SystemError> {
        self.changes.record(format!(
            "write_events {name} {}",
            text.map_or("none".to_string(), |text| text.lines().count().to_string())
        ));
        Ok(())
    }

    fn allows_local_repositories(&self) -> bool {
        self.allows_local
    }

    fn installed_manifest(&self, _name: &str) -> Result<Option<String>, SystemError> {
        Ok(self.manifest.clone())
    }

    fn remove_package(&self, name: &str) -> Result<(), SystemError> {
        self.changes.record(format!("remove_package {name}"));
        Ok(())
    }

    fn forget_marks(&self, name: &str) -> Result<(), SystemError> {
        self.changes.record(format!("forget_marks {name}"));
        Ok(())
    }

    fn write_repositories(&self, text: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("write_repositories {}", text.replace('\n', " | ")));
        Ok(())
    }

    fn write_signers(&self, name: &str, text: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("write_signers {name} {}", text.trim_end()));
        Ok(())
    }

    fn forget_repository(&self, name: &str) -> Result<(), SystemError> {
        self.changes.record(format!("forget_repository {name}"));
        Ok(())
    }
}
