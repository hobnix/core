//! A fake of the parts of the machine: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::error::{SystemErrorKind, SystemName};
use crate::system::parts::{Overlay, PartFolder, Parts, Switch};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`Parts`].
#[derive(Debug, Clone, Default)]
pub struct FakeParts {
    /// The folders, the first root first.
    pub folders: Vec<PartFolder>,
    /// The text of the file of the capabilities the system was built with; None is no file.
    pub built: Option<String>,
    /// The text of `capabilities-on`; None is no file.
    pub overlay_on: Option<String>,
    /// The text of `capabilities-off`; None is no file.
    pub overlay_off: Option<String>,
    /// The rows of the tables of capabilities.
    pub switches: Vec<Switch>,
    /// The runtime settings that are set, by key.
    pub settings: BTreeMap<String, String>,
    /// Those of them that are only in the old file of `/etc/hs`: they have no file of their own.
    pub legacy_only: BTreeSet<String>,
    /// What the changes wrote: a value, or None for a setting that was removed. Clones share it, so a test sees what a change did.
    pub written: Arc<Mutex<BTreeMap<String, Option<String>>>>,
}

impl FakeParts {
    /// The value of a setting now: what a change wrote, else what the test put in.
    fn now(&self, key: &str) -> Option<String> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        match written.get(key) {
            Some(change) => change.clone(),
            None => self.settings.get(key).cloned(),
        }
    }
}

impl Parts for FakeParts {
    fn folders(&self) -> Result<Vec<PartFolder>, SystemError> {
        Ok(self.folders.clone())
    }

    fn built_capabilities(&self) -> Result<Option<String>, SystemError> {
        Ok(self.built.clone())
    }

    fn overlay(&self, which: Overlay) -> Result<Option<String>, SystemError> {
        Ok(match which {
            Overlay::On => self.overlay_on.clone(),
            Overlay::Off => self.overlay_off.clone(),
        })
    }

    fn switches(&self) -> Result<Vec<Switch>, SystemError> {
        Ok(self.switches.clone())
    }

    fn setting(&self, key: &str) -> Result<Option<String>, SystemError> {
        Ok(self.now(key))
    }

    fn setting_with_legacy(&self, key: &str, _legacy: &str) -> Result<Option<String>, SystemError> {
        Ok(self.now(key))
    }

    fn setting_path(&self, key: &str) -> Result<Option<PathBuf>, SystemError> {
        Ok((!key.is_empty() && !key.contains('/'))
            .then(|| PathBuf::from("/var/lib/hs/settings").join(key)))
    }

    fn web_variable(&self, _name: &str) -> Result<Option<String>, SystemError> {
        Ok(None)
    }

    fn has_setting_file(&self, key: &str) -> Result<bool, SystemError> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(match written.get(key) {
            Some(change) => change.is_some(),
            None => self.settings.contains_key(key) && !self.legacy_only.contains(key),
        })
    }

    fn write_setting(&self, key: &str, value: &str) -> Result<(), SystemError> {
        if key.is_empty() || key.contains('/') {
            return Err(SystemError::new(
                SystemName::Machine,
                "write",
                key,
                SystemErrorKind::Refused,
            ));
        }
        let change = (!value.is_empty()).then(|| value.to_string());
        self.written
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_string(), change);
        Ok(())
    }

    fn remove_setting(&self, key: &str) -> Result<(), SystemError> {
        self.write_setting(key, "")
    }
}
