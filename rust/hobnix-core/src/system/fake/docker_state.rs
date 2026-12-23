//! A fake of what the host keeps about Docker: what a test puts in is what it gets.

use crate::system::docker_state::DockerState;
use crate::system::error::SystemError;

/// The fake [`DockerState`].
#[derive(Debug, Clone, Default)]
pub struct FakeDockerState {
    /// The compose project of the manager; empty for none.
    pub manager: String,
}

impl DockerState for FakeDockerState {
    fn manager_project(&self) -> Result<String, SystemError> {
        Ok(self.manager.clone())
    }

    fn manager_name(&self) -> Result<String, SystemError> {
        Ok(self.manager.clone())
    }
}
