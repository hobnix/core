//! A fake of what the host keeps about Docker: what a test puts in is what it gets.

use crate::system::docker_state::{DockerState, TokenFile};
use crate::system::error::SystemError;
use std::collections::BTreeMap;

/// The fake [`DockerState`].
#[derive(Debug, Clone, Default)]
pub struct FakeDockerState {
    /// The compose project of the manager; empty for none.
    pub manager: String,
    /// Where the share `apps` is mounted in the container; empty is `/shares/apps`.
    pub apps_root: String,
    /// The lines of the list of registry logins.
    pub registries: Vec<String>,
    /// What is at the token file of a registry; a host that is not here has nothing.
    pub tokens: BTreeMap<String, TokenFile>,
}

impl DockerState for FakeDockerState {
    fn manager_project(&self) -> Result<String, SystemError> {
        Ok(self.manager.clone())
    }

    fn manager_name(&self) -> Result<String, SystemError> {
        Ok(self.manager.clone())
    }

    fn apps_root(&self) -> Result<String, SystemError> {
        Ok(if self.apps_root.is_empty() {
            "/shares/apps".to_string()
        } else {
            self.apps_root.clone()
        })
    }

    fn registry_lines(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.registries.clone())
    }

    fn token_file(&self, host: &str) -> Result<TokenFile, SystemError> {
        Ok(self.tokens.get(host).copied().unwrap_or(TokenFile::Absent))
    }
}
