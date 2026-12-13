//! What a finished script call says: its whole text, and whether it succeeded.

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::process::Finished;

/// The text of a whole answer.
pub(super) fn whole_text(finished: &Finished) -> Option<String> {
    (!finished.is_stdout_cut).then(|| String::from_utf8_lossy(&finished.stdout).into_owned())
}

/// Ok for exit code 0, else `exited` with the code.
pub(super) fn succeeded(
    finished: &Finished,
    action: &'static str,
    object: &str,
) -> Result<(), SystemError> {
    match finished.code {
        Some(0) => Ok(()),
        code => Err(SystemError::new(
            SystemName::Scripts,
            action,
            object,
            SystemErrorKind::Exited(code),
        )),
    }
}
