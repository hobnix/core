//! A fake of what the host keeps about Docker: what a test puts in is what it gets.

use crate::system::docker_state::DockerState;
use crate::system::error::SystemError;

/// The fake [`DockerState`].
#[derive(Debug, Clone, Default)]
pub struct FakeDockerState {
    /// The compose project of the manager; empty for none.
    pub manager: String,
    /// Where the share `apps` is mounted in the container; empty is `/shares/apps`.
    pub apps_root: String,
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
}
