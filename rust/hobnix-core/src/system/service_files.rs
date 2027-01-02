//! The descriptions of the services, `services.d/<name>.toml` (`HS_SERVICES_DIR`, else below the state folder). scripts/services.py writes
//! them; here they are only read.

use super::config::Config;
use std::fmt;
use std::fs;
use std::path::PathBuf;

/// One description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceFile {
    /// The file name without `.toml`.
    pub name: String,
    /// The text; None when the file cannot be read as text.
    pub text: Option<String>,
}

/// The folder of the descriptions. Every method only reads.
pub trait ServiceFiles: fmt::Debug + Send + Sync {
    /// Read. Every `*.toml` of the folder, sorted by file name; none when there is no folder.
    fn all(&self) -> Vec<ServiceFile>;
}

/// The [`ServiceFiles`] of this machine.
#[derive(Debug)]
pub(crate) struct ServiceFolder {
    folder: PathBuf,
}

impl ServiceFolder {
    pub(crate) fn new(config: &Config) -> ServiceFolder {
        let folder = config
            .filled("HS_SERVICES_DIR")
            .map_or_else(|| config.state_folder().join("services.d"), PathBuf::from);
        ServiceFolder { folder }
    }
}

impl ServiceFiles for ServiceFolder {
    fn all(&self) -> Vec<ServiceFile> {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.strip_suffix(".toml").is_some())
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|file| ServiceFile {
                text: fs::read_to_string(self.folder.join(&file)).ok(),
                name: file.strip_suffix(".toml").unwrap_or(&file).to_string(),
            })
            .collect()
    }
}
