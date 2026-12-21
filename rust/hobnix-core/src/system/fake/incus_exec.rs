//! The commands inside an instance, for the fake Incus: the answers of the reads and the record of the changes.

use crate::locks::InstanceName;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::fake::FakeIncus;

impl FakeIncus {
    /// A change inside an instance: noted as `exec <instance> <words>`; fails as the other changes do.
    pub(super) fn run_inside(
        &self,
        name: &InstanceName,
        command: &[&str],
    ) -> Result<(), SystemError> {
        self.changes
            .record(format!("exec {name} {}", command.join(" ")));
        match self.change_failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "exec",
                name.as_str(),
                kind,
            )),
            None => Ok(()),
        }
    }

    /// A read inside an instance: what the test said it prints; a command it did not name fails.
    pub(super) fn read_inside(
        &self,
        name: &InstanceName,
        command: &[&str],
    ) -> Result<String, SystemError> {
        let key = format!("{name} {}", command.join(" "));
        self.exec_answers.get(&key).cloned().ok_or_else(|| {
            SystemError::new(
                SystemName::Incus,
                "exec",
                name.as_str(),
                SystemErrorKind::Exited(Some(1)),
            )
        })
    }
}
