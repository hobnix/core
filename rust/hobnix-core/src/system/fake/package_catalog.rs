//! A fake of the catalog of the repositories: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::package_catalog::{
    CatalogRepository, Catalogued, PackageCatalog, RemoteRepository, Synced, Verdict,
};
use std::collections::BTreeMap;

/// The fake [`PackageCatalog`].
#[derive(Debug, Clone, Default)]
pub struct FakePackageCatalog {
    /// What each repository offers, by name; a repository that is not here is `Refused`.
    pub offers: BTreeMap<String, Catalogued>,
    /// What a fetch of each repository finds, by name; a repository that is not here is `Refused`.
    pub synced: BTreeMap<String, Verdict<Synced>>,
}

impl PackageCatalog for FakePackageCatalog {
    fn sync(&self, repository: &RemoteRepository) -> Result<Verdict<Synced>, SystemError> {
        let name = &repository.described.name;
        Ok(self
            .synced
            .get(name)
            .cloned()
            .unwrap_or_else(|| Verdict::Refused(format!("{name}: it cannot be reached"))))
    }

    fn listed(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError> {
        Ok(self
            .offers
            .get(&repository.name)
            .cloned()
            .unwrap_or_else(|| {
                Catalogued::Refused(format!("{}: no index yet (hs pkg fetch)", repository.name))
            }))
    }
}
