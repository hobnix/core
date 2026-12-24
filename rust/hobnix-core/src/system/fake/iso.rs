//! A fake of the ISO library: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::error::{SystemErrorKind, SystemName};
use crate::system::iso::{Iso, IsoImage, SourceFile};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`Iso`].
#[derive(Debug, Clone, Default)]
pub struct FakeIso {
    /// The folder of the library.
    pub dir: PathBuf,
    /// The images.
    pub images: Vec<IsoImage>,
    /// File names in the folder that are not images (a folder, a link, a half download).
    pub others: Vec<String>,
    /// The files at absolute paths, by path.
    pub sources: BTreeMap<String, SourceFile>,
    /// The free bytes; None when `df` gives none.
    pub free: Option<u64>,
    /// What servers say, by URL; no entry is 0.
    pub remote_sizes: BTreeMap<String, u64>,
    /// The names `remove_image` was asked for, in order. Clones share it, so a test sees what a change did.
    pub removed: Arc<Mutex<Vec<String>>>,
    /// Every removal fails.
    pub is_removal_refused: bool,
}

impl Iso for FakeIso {
    fn dir(&self) -> Result<PathBuf, SystemError> {
        Ok(self.dir.clone())
    }

    fn images(&self) -> Result<Vec<IsoImage>, SystemError> {
        Ok(self.images.clone())
    }

    fn exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.images.iter().any(|image| image.name == name)
            || self.others.iter().any(|other| other == name))
    }

    fn source_file(&self, path: &str) -> Result<SourceFile, SystemError> {
        Ok(self.sources.get(path).copied().unwrap_or_default())
    }

    fn free_bytes(&self) -> Result<Option<u64>, SystemError> {
        Ok(self.free)
    }

    fn remote_size(&self, url: &str) -> Result<u64, SystemError> {
        Ok(self.remote_sizes.get(url).copied().unwrap_or(0))
    }

    fn remove_image(&self, name: &str) -> Result<(), SystemError> {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name.to_string());
        if self.is_removal_refused {
            return Err(SystemError::new(
                SystemName::Iso,
                "remove",
                name,
                SystemErrorKind::Refused,
            ));
        }
        Ok(())
    }
}
