//! What the host keeps about Docker, read only (ADR 0036 SA1): the compose project of the manager (scripts/lib/docker-apps.sh
//! `docker_manager_project`): the first line of `docker-manager-legacy` in the state folder, else the setting `dockerManager`.

use super::config::Config;
use super::error::SystemError;
use super::parts::{PartFiles, Parts};
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

/// The file is one word; more than this is not read.
const FILE_LIMIT: u64 = 4096;

/// The state of Docker kept on the host.
pub trait DockerState: fmt::Debug + Send + Sync {
    /// Read. The compose project of the manager, which is not an app of the person: `arcane` or `portainer`, else empty. The legacy file wins
    /// over the setting `dockerManager`.
    ///
    /// # Errors
    /// None today.
    fn manager_project(&self) -> Result<String, SystemError>;
}

/// The [`DockerState`] of this machine.
#[derive(Debug)]
pub(crate) struct DockerFiles {
    legacy: PathBuf,
    parts: PartFiles,
}

impl DockerFiles {
    pub(crate) fn new(config: &Config) -> DockerFiles {
        DockerFiles {
            legacy: config.state_folder().join("docker-manager-legacy"),
            parts: PartFiles::new(config),
        }
    }
}

/// The first line of a file, without its end; None when the file cannot be read (`head -n 1`, then `|| true`).
fn first_line(path: &std::path::Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(FILE_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.split('\n').next().unwrap_or_default().to_string())
}

impl DockerState for DockerFiles {
    fn manager_project(&self) -> Result<String, SystemError> {
        let mut manager = self.parts.setting("dockerManager")?.unwrap_or_default();
        if let Some(legacy) = first_line(&self.legacy).filter(|line| !line.is_empty()) {
            manager = legacy;
        }
        Ok(match manager.as_str() {
            "arcane" | "portainer" => manager,
            _ => String::new(),
        })
    }
}
