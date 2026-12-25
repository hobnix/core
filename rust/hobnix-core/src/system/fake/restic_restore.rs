//! A fake of restic for `hs backup restore`: the call is recorded, the answers a test puts in are given back.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::restic_restore::{ResticRestorer, RestoreCall};
use std::sync::Mutex;

/// The fake [`ResticRestorer`].
#[derive(Debug, Default)]
pub struct FakeResticRestorer {
    /// The lines `restore` writes.
    pub lines: Vec<String>,
    /// Whether `restore` ends with an error.
    pub failing: bool,
    /// The calls so far; use [`FakeResticRestorer::calls`] to read them.
    pub calls: Mutex<Vec<String>>,
}

impl FakeResticRestorer {
    /// The calls so far, one text each: `restore <snapshot> --tag <tag> --target <target> --include <path> ...`.
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

impl ResticRestorer for FakeResticRestorer {
    fn restore(
        &self,
        call: &RestoreCall<'_>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        if let Ok(mut calls) = self.calls.lock() {
            let tag = call
                .tag
                .map_or_else(String::new, |tag| format!(" --tag {tag}"));
            let mut includes = String::new();
            for include in call.includes {
                includes.push_str(" --include ");
                includes.push_str(include);
            }
            calls.push(format!(
                "restore {}{tag} --target {}{includes}",
                call.snapshot,
                call.target.display(),
            ));
        }
        for line in &self.lines {
            on_line(line);
        }
        if self.failing {
            return Err(SystemError::new(
                SystemName::Volumes,
                "restore with",
                "restic",
                SystemErrorKind::Exited(Some(1)),
            ));
        }
        Ok(())
    }
}
