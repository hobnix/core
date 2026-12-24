//! What the host keeps about Docker, read only (ADR 0036 SA1): the compose project of the manager (scripts/lib/docker-apps.sh
//! `docker_manager_project`): the first line of `docker-manager-legacy` in the state folder, else the setting `dockerManager`; and the registry
//! logins (scripts/lib/docker-auth.sh): the list `docker-registries.tsv` and what is at the token file of each, whose content is never read.

use super::config::Config;
use super::error::SystemError;
use super::parts::{PartFiles, Parts};
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

/// The file is one word; more than this is not read.
const FILE_LIMIT: u64 = 4096;
/// The list of registry logins is small; more than this is not read.
const REGISTRIES_LIMIT: u64 = 1024 * 1024;

/// What is at the token file `docker-registry-<host>` of a registry login; its content is never read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenFile {
    /// The file is there (a link to the vault that can be followed too).
    Present,
    /// A link whose target is not there: the vault is closed, or the secret is gone.
    Dangling,
    /// Nothing.
    Absent,
}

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

    /// Read. The lines of the list of registry logins (`host<TAB>user`), as they are in the file; none when it is missing or empty.
    ///
    /// # Errors
    /// None today.
    fn registry_lines(&self) -> Result<Vec<String>, SystemError>;

    /// Read. What is at the token file of the registry; only the file's kind is looked at, never its content.
    ///
    /// # Errors
    /// None today.
    fn token_file(&self, host: &str) -> Result<TokenFile, SystemError>;
}

/// The [`DockerState`] of this machine.
#[derive(Debug)]
pub(crate) struct DockerFiles {
    legacy: PathBuf,
    apps_root: String,
    state: PathBuf,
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
            state: config.state_folder().clone(),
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

    fn registry_lines(&self) -> Result<Vec<String>, SystemError> {
        let mut bytes = Vec::new();
        let read = fs::File::open(self.state.join("docker-registries.tsv"))
            .and_then(|file| file.take(REGISTRIES_LIMIT).read_to_end(&mut bytes));
        if read.is_err() {
            return Ok(Vec::new());
        }
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_string)
            .collect())
    }

    fn token_file(&self, host: &str) -> Result<TokenFile, SystemError> {
        let path = self.state.join(["docker-registry-", host].concat());
        if path.exists() {
            return Ok(TokenFile::Present);
        }
        Ok(
            if fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink()) {
                TokenFile::Dangling
            } else {
                TokenFile::Absent
            },
        )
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
