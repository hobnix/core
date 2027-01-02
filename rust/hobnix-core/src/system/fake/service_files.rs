//! Service descriptions from memory.

use crate::system::{ServiceFile, ServiceFiles};

/// The descriptions of a test.
#[derive(Debug, Default)]
pub struct FakeServiceFiles {
    /// In the order they are listed.
    pub files: Vec<ServiceFile>,
}

impl ServiceFiles for FakeServiceFiles {
    fn all(&self) -> Vec<ServiceFile> {
        self.files.clone()
    }
}
