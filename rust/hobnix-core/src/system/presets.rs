//! The preset files, read only (ADR 0036 SA1): `presets/<name>.toml` of the checkout, as scripts/preset.py finds them.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

/// A preset file is a few lines; more than this is not read.
const FILE_LIMIT: u64 = 1 << 20;
/// Where the machine file is when nothing says otherwise.
const DEFAULT_MACHINE_FILE: &str = "/etc/nixos/machine.toml";

/// One preset file: its name (the file name without `.toml`) and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetFile {
    /// The name.
    pub name: String,
    /// The text.
    pub text: String,
}

/// The preset files.
pub trait Presets: fmt::Debug + Send + Sync {
    /// Read. Every `*.toml` file of the presets folder, sorted by name.
    ///
    /// # Errors
    /// `Unparsable` when the folder or a file cannot be read (the script ends with exit 1, not 2).
    fn files(&self) -> Result<Vec<PresetFile>, SystemError>;
}

/// The [`Presets`] of this machine.
#[derive(Debug)]
pub(crate) struct PresetFolder {
    folder: PathBuf,
}

impl PresetFolder {
    pub(crate) fn new(config: &Config) -> PresetFolder {
        // preset.py: HS_PRESETS_DIR, the folder next to the scripts, the folder next to machine.toml; the first that exists
        let beside = PathBuf::from(
            config
                .filled("HS_MACHINE_FILE")
                .unwrap_or(DEFAULT_MACHINE_FILE),
        )
        .parent()
        .map(|folder| folder.join("presets"));
        let own = config.scripts_folder().and_then(|scripts| {
            PathBuf::from(scripts)
                .parent()
                .map(|root| root.join("presets"))
        });
        let folder = [
            config.filled("HS_PRESETS_DIR").map(PathBuf::from),
            own.clone(),
            beside,
        ]
        .into_iter()
        .flatten()
        .find(|candidate| candidate.exists())
        .or(own)
        .unwrap_or_else(|| PathBuf::from("presets"));
        PresetFolder { folder }
    }
}

fn unreadable(object: &str) -> SystemError {
    SystemError::new(
        SystemName::Presets,
        "read",
        object,
        SystemErrorKind::Unparsable,
    )
}

impl Presets for PresetFolder {
    fn files(&self) -> Result<Vec<PresetFile>, SystemError> {
        let entries = fs::read_dir(&self.folder)
            .ok()
            .ok_or_else(|| unreadable("presets"))?;
        let mut file_names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|file_name| file_name.strip_suffix(".toml").is_some())
            .collect();
        // sorted with the suffix, as listdir and sorted do: `a-1.toml` comes before `a.toml`
        file_names.sort();
        let names = file_names
            .iter()
            .filter_map(|file_name| file_name.strip_suffix(".toml"));
        let mut files = Vec::new();
        for name in names {
            let file_name = format!("{name}.toml");
            let name = name.to_string();
            let mut bytes = Vec::new();
            fs::File::open(self.folder.join(&file_name))
                .and_then(|file| file.take(FILE_LIMIT).read_to_end(&mut bytes))
                .ok()
                .ok_or_else(|| unreadable(&file_name))?;
            let text = String::from_utf8(bytes)
                .ok()
                .ok_or_else(|| unreadable(&file_name))?;
            files.push(PresetFile { name, text });
        }
        Ok(files)
    }
}
