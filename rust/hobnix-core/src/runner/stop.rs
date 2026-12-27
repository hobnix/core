//! A stop request for a core job (ADR 0038 JR18, ADR 0036 OP11): the class of the running step decides. `now` stops the unit,
//! `at-safe-point` leaves a request the runner honours at its next safe point, `never` is refused with the reason. No force stop
//! exists.

use super::{CancelVerdict, JobEvent, JobEvents, StopBook, declared_cancel, verdict};
use crate::ops::{CancelClass, packaged};
use crate::system::Host;
use crate::{Error, Result};

/// What a stop request got (JR18, OP11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopping {
    /// The unit was stopped and the record says `cancelled`.
    Stopped,
    /// The job stops at its next safe point; until then it shows as running with the request.
    AtNextSafePoint,
}

/// The class a step word names (the words of [`CancelClass::word`]).
fn class_of(job: &str, word: &str) -> Result<CancelClass> {
    match word {
        "now" => Ok(CancelClass::Now),
        "at-safe-point" => Ok(CancelClass::AtSafePoint),
        "never" => Ok(CancelClass::Never),
        other => Err(Error::failed(format!(
            "job {job}: unknown stop class {other}"
        ))),
    }
}

/// Stops the core job `job` for `by`, or asks it to stop at its next safe point. `apply == false` only answers (the plan): nothing
/// is written and nothing is stopped. A stop that ended the record writes its one `job.cancelled` (`job stopped by <by>`) to
/// `events`.
///
/// # Errors
///
/// `Refused` for a job that has ended or is no core job, or whose running step is `never` (the text of [`verdict`]); `Failed`
/// when the record cannot be read or written, or the unit does not stop (the request is taken back then).
pub fn stop_job(
    job: &str,
    by: &str,
    apply: bool,
    host: &Host,
    book: &dyn StopBook,
    events: &dyn JobEvents,
) -> Result<Stopping> {
    let Some((operation, word, unit)) = book.class(job)? else {
        return Err(Error::refused(format!(
            "job {job} is not running, or is no core job"
        )));
    };
    let class = match word {
        Some(word) => class_of(job, &word)?,
        None => declared_cancel(&operation)
            .or_else(|| packaged::declared_cancel(host, &operation))
            .ok_or_else(|| Error::refused(format!("no change is called {operation}")))?,
    };
    match verdict(class, &operation) {
        CancelVerdict::Refused(error) => Err(error),
        CancelVerdict::AtNextSafePoint => {
            if apply {
                book.request(job, by, true)?;
            }
            Ok(Stopping::AtNextSafePoint)
        }
        CancelVerdict::StopNow => {
            if !apply {
                return Ok(Stopping::Stopped);
            }
            book.request(job, by, false)?;
            if let Err(cause) = host.systemd().stop_unit(&unit) {
                // the job still runs: the record must not keep a request nobody acts on
                if book.withdraw(job).is_err() {
                    // The record cannot be written: the failed stop is the line to show; the request stays until the job ends.
                }
                return Err(Error::failed("the job did not stop").because(cause));
            }
            // the one job.cancelled of this stop; none when the job's own end came first and wrote its event (ADR 0005 rule 9)
            if book.stopped(job)? && events.send(&JobEvent::stopped_by(job, by)).is_err() {
                // best effort: the record says cancelled, and the web interface follows its counter
            }
            Ok(Stopping::Stopped)
        }
    }
}
