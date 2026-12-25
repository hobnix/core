//! The running core jobs that an update, a rebuild or a rollback must not cut off (ADR 0038 JR19): those in a step of the class
//! `at-safe-point` or `never`. Before its first step a job counts with the class its change declares.

use super::{StopBook, declared_cancel};
use crate::ops::{CancelClass, packaged};
use crate::system::{Host, UnitName};
use crate::{Error, Result};

/// A running core job in a step that must not be cut off (JR19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsafeJob {
    /// The job id.
    pub job: String,
    /// The operation the job runs.
    pub operation: String,
    /// The class word of its running step, or the declared one before the first step.
    pub class: &'static str,
}

/// The classes a step word can name.
const CLASSES: [CancelClass; 3] = [
    CancelClass::Now,
    CancelClass::AtSafePoint,
    CancelClass::Never,
];

/// The running core jobs whose step is `at-safe-point` or `never`: each core job (it has a details file) whose unit is alive,
/// ordered by job id. A unit whose state systemd does not tell counts as alive.
///
/// # Errors
///
/// `Failed` when the jobs directory, a record or its details cannot be read while its unit is alive, or its class word is unknown
/// (fails closed: the caller refuses).
pub fn unsafe_jobs(host: &Host, book: &dyn StopBook) -> Result<Vec<UnsafeJob>> {
    let mut found = Vec::new();
    for job in book.core_jobs()? {
        let unit = UnitName::for_job(&job)?;
        // no answer from systemd: the job might run, so it is read
        if !host.systemd().unit_activity(unit.as_str()).unwrap_or(true) {
            continue;
        }
        let Some((operation, word, _)) = book.class(&job)? else {
            continue;
        };
        let class = match word {
            Some(word) => CLASSES
                .into_iter()
                .find(|class| class.word() == word)
                .ok_or_else(|| Error::failed(format!("job {job}: unknown stop class {word}")))?,
            None => declared_cancel(&operation)
                .or_else(|| packaged::declared_cancel(host, &operation))
                .ok_or_else(|| {
                    Error::failed(format!("job {job}: no change is called {operation}"))
                })?,
        };
        if class != CancelClass::Now {
            found.push(UnsafeJob {
                job,
                operation,
                class: class.word(),
            });
        }
    }
    found.sort_by(|left, right| left.job.cmp(&right.job));
    Ok(found)
}
