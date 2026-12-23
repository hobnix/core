//! A fake of the preset files: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::presets::{PresetFile, Presets};

/// The fake [`Presets`].
#[derive(Debug, Clone, Default)]
pub struct FakePresets {
    /// The files, sorted by name.
    pub files: Vec<PresetFile>,
}

impl Presets for FakePresets {
    fn files(&self) -> Result<Vec<PresetFile>, SystemError> {
        Ok(self.files.clone())
    }
}
