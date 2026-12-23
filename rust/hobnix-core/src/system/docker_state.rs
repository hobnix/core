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

    /// Read. The manager of the status row (`manager_name` of scripts/docker.sh): the first line of the legacy file, else the setting
    /// `dockerManager`, else `portainer` or `arcane` (in this order) when the installed package of that name provides a docker manager;
    /// empty when none.
    ///
    /// # Errors
    /// None today.
    fn manager_name(&self) -> Result<String, SystemError>;

    /// Read. Where the share `apps` is mounted inside the container (`DOCKER_APPS_ROOT`, the knob `HS_DOCKER_APPS_ROOT`).
    ///
    /// # Errors
    /// None today.
    fn apps_root(&self) -> Result<String, SystemError>;
}

/// The [`DockerState`] of this machine.
#[derive(Debug)]
pub(crate) struct DockerFiles {
    legacy: PathBuf,
    apps_root: String,
    packages: PathBuf,
    parts: PartFiles,
}

impl DockerFiles {
    pub(crate) fn new(config: &Config) -> DockerFiles {
        DockerFiles {
            legacy: config.state_folder().join("docker-manager-legacy"),
            apps_root: config
                .filled("HS_DOCKER_APPS_ROOT")
                .unwrap_or("/shares/apps")
                .to_string(),
            packages: config.state_folder().join("packages/current"),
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
    fn manager_name(&self) -> Result<String, SystemError> {
        let mut manager = first_line(&self.legacy).unwrap_or_default();
        if manager.is_empty() {
            manager = self.parts.setting("dockerManager")?.unwrap_or_default();
        }
        if manager.is_empty() {
            for name in ["portainer", "arcane"] {
                let manifest = self.packages.join(name).join("package.toml");
                if fs::read(&manifest).is_ok_and(|bytes| contains(&bytes, b"docker-manager")) {
                    return Ok(name.to_string());
                }
            }
        }
        Ok(manager)
    }

    fn apps_root(&self) -> Result<String, SystemError> {
        Ok(self.apps_root.clone())
    }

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

/// `grep -q`: the text is somewhere in the bytes.
fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}
