//! Which change a stored operation name runs (N4): `hobnix job run <id>` reads the name from the job's details.

use super::{
    Credentials, Ended, JobBook, JobDesk, LiveSignals, Locker, Locking, Outcome, RunWith, Signals,
    StoreBook, run_change, wait_for,
};
use crate::jobs::Details;
use crate::ops::instance::{InstanceStart, InstanceStop};
use crate::ops::{Change, Plan};
use crate::system::Host;
use crate::{Error, Result};
use serde::Deserialize;
use std::path::Path;

/// How a stored job of one change is run: [`run_as`] of that change.
type Runner = fn(
    &str,
    &Details,
    &Host,
    &dyn JobBook,
    &dyn Signals,
    Option<&Path>,
    Locking<'_>,
) -> Result<Ended>;

/// The changes a core job can run, by operation name.
const CHANGES: &[(&str, Runner)] = &[
    (InstanceStart::DECLARATION.name, run_as::<InstanceStart>),
    (InstanceStop::DECLARATION.name, run_as::<InstanceStop>),
];

/// The changes of the runner's tests.
#[cfg(test)]
const TEST_CHANGES: &[(&str, Runner)] = &[
    (
        super::fake::ScriptedChange::DECLARATION.name,
        run_as::<super::fake::ScriptedChange>,
    ),
    (
        super::fake::PasswordChange::DECLARATION.name,
        run_as::<super::fake::PasswordChange>,
    ),
];

#[cfg(not(test))]
fn test_changes() -> &'static [(&'static str, Runner)] {
    &[]
}

#[cfg(test)]
fn test_changes() -> &'static [(&'static str, Runner)] {
    TEST_CHANGES
}

/// Runs a stored job: reads its input and plan from the details (N4) and calls `run_change` of the change its operation names, whose
/// passwords are in `credentials` (`$CREDENTIALS_DIRECTORY`; None when the unit got none) and which takes its locks as `locking`
/// says.
///
/// # Errors
///
/// `Refused` for an operation that is no change; else as [`run_as`].
pub fn run_stored(
    job: &str,
    details: &Details,
    host: &Host,
    book: &dyn JobBook,
    signals: &dyn Signals,
    credentials: Option<&Path>,
    locking: Locking<'_>,
) -> Result<Ended> {
    let operation = details.operation.as_str();
    let runner = runner_of(operation)
        .ok_or_else(|| Error::refused(format!("no change is called {operation}")))?;
    runner(job, details, host, book, signals, credentials, locking)
}

fn runner_of(operation: &str) -> Option<Runner> {
    CHANGES
        .iter()
        .chain(test_changes())
        .find(|(name, _)| *name == operation)
        .map(|(_, runner)| *runner)
}

/// What `hobnix job run <id>` does inside the unit of a core job: reads its details from the record files and runs its change with
/// the scripts' refresh signal. A queued core job that cannot run (no details, an operation that is no change) ends `failed`
/// before it ran; any other record, such as a shell job's, is left as it is. `credentials` is as in [`run_stored`]. The locks are
/// taken by `locker`, waiting as the record's `source` asks ([`wait_for`]).
///
/// # Errors
///
/// `Refused` for a job without details or whose operation is no change; else as [`run_stored`].
pub fn run_job(
    job: &str,
    book: StoreBook<'_>,
    host: &Host,
    credentials: Option<&Path>,
    locker: &dyn Locker,
) -> Result<Ended> {
    let Some(details) = book.store.load_details(job)? else {
        return Err(unstarted(book, job, format!("job {job} has no details")));
    };
    if runner_of(&details.operation).is_none() {
        let text = format!("no change is called {}", details.operation);
        return Err(unstarted(book, job, text));
    }
    let source = book.store.load(job)?.source;
    let locking = Locking {
        locker,
        wait: wait_for(source.as_deref()),
    };
    let signals = LiveSignals { host };
    run_stored(job, &details, host, &book, &signals, credentials, locking)
}

/// The refusal `text`, after the job was ended unstarted when it is a queued core job.
fn unstarted(book: StoreBook<'_>, job: &str, text: String) -> Error {
    let error = Error::refused(text);
    if book.end_unstarted(job, &error).is_err() {
        // Not a queued core job, or its record cannot be written: the refusal is the line to show, and the record stays as it is.
    }
    error
}

/// Runs the stored job `job` of the change `C`, whose details these are. An input or plan that does not fit `C` ends the job `failed`
/// without running anything. `apply` may read the passwords `C` declares from `credentials`; the locks are taken as `locking` says.
///
/// # Errors
///
/// As [`run_change`]: only when the job cannot begin.
pub fn run_as<C: Change>(
    job: &str,
    details: &Details,
    host: &Host,
    book: &dyn JobBook,
    signals: &dyn Signals,
    credentials: Option<&Path>,
    locking: Locking<'_>,
) -> Result<Ended> {
    let stored = C::Input::deserialize(&details.input).and_then(|input| {
        let plan = Plan::<C::Facts>::deserialize(&details.plan)?;
        Ok((input, plan))
    });
    match stored {
        Ok((input, plan)) => {
            let passwords = Credentials::from_directory(credentials, C::CREDENTIALS);
            let with = RunWith {
                credentials: &passwords,
                locking,
            };
            run_change::<C>(job, &input, &plan, host, book, signals, &with)
        }
        Err(cause) => {
            book.begin(job)?;
            let error = Error::failed(format!(
                "job {job}: the stored input does not fit {}",
                C::DECLARATION.name
            ))
            .because(cause);
            let outcome = Outcome::Failed(error);
            let problems = book.end(job, &outcome).err().into_iter().collect();
            Ok(Ended { outcome, problems })
        }
    }
}

#[cfg(test)]
mod tests;
