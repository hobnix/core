//! A fake of restic for `hs backup prune`: every call is recorded, the answers a test puts in are given back.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::restic_prune::{ResticPrune, Retention};
use std::path::Path;
use std::sync::Mutex;

/// The fake [`ResticPrune`].
#[derive(Debug, Default)]
pub struct FakeResticPrune {
    /// The answer of `list locks`.
    pub locks: Vec<u8>,
    /// Whether `list locks` ends with an error.
    pub failing_locks: bool,
    /// Whether `unlock` ends with an error (the caller ignores it).
    pub failing_unlock: bool,
    /// The lines `forget --prune` writes.
    pub lines: Vec<String>,
    /// Whether `forget --prune` ends with an error.
    pub failing_forget: bool,
    /// The lines `check` writes.
    pub check_lines: Vec<String>,
    /// The exit code `check` ends with when it fails.
    pub check_exit: Option<i32>,
    /// The calls so far; use [`FakeResticPrune::calls`] to read them.
    pub calls: Mutex<Vec<String>>,
}

impl FakeResticPrune {
    /// The calls so far, one text each: `unlock`, `unlock --remove-all`, `list locks`, `forget keep 7/4/6`.
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }

    fn record(&self, call: String) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(call);
        }
    }
}

fn exited(action: &'static str) -> SystemError {
    SystemError::new(
        SystemName::Volumes,
        action,
        "restic",
        SystemErrorKind::Exited(Some(1)),
    )
}

impl ResticPrune for FakeResticPrune {
    fn unlock(&self, _: &Path, _: &Path, remove_all: bool) -> Result<(), SystemError> {
        self.record(
            if remove_all {
                "unlock --remove-all"
            } else {
                "unlock"
            }
            .to_string(),
        );
        if self.failing_unlock {
            return Err(exited("unlock with"));
        }
        Ok(())
    }

    fn locks(&self, _: &Path, _: &Path) -> Result<Vec<u8>, SystemError> {
        self.record("list locks".to_string());
        if self.failing_locks {
            return Err(exited("list the locks with"));
        }
        Ok(self.locks.clone())
    }

    fn forget_and_prune(
        &self,
        _: &Path,
        _: &Path,
        keep: Retention,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        self.record(format!(
            "forget keep {}/{}/{}",
            keep.daily, keep.weekly, keep.monthly
        ));
        for line in &self.lines {
            on_line(line);
        }
        if self.failing_forget {
            return Err(exited("forget and prune with"));
        }
        Ok(())
    }

    fn check_subset(
        &self,
        _: &Path,
        _: &Path,
        percent: u32,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        self.record(format!("check subset {percent}%"));
        for line in &self.check_lines {
            on_line(line);
        }
        if let Some(code) = self.check_exit {
            return Err(SystemError::new(
                SystemName::Volumes,
                "check with",
                "restic",
                SystemErrorKind::Exited(Some(code)),
            ));
        }
        Ok(())
    }
}
