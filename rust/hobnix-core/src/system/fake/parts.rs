//! A fake of the parts of the machine: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::parts::{Overlay, PartFolder, Parts, Switch};
use std::collections::BTreeMap;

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
        Ok(self.settings.get(key).cloned())
    }

    fn setting_with_legacy(&self, key: &str, _legacy: &str) -> Result<Option<String>, SystemError> {
        Ok(self.settings.get(key).cloned())
    }
}
