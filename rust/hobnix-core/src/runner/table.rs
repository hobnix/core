//! Which change a stored operation name runs (N4): `hobnix job run <id>` reads the name from the job's details.

use super::{
    Credentials, Ended, JobBook, JobDesk, JobEvent, JobEvents, LiveSignals, Locker, Locking,
    LogEvents, Outcome, RunWith, StoreBook, Tell, run_change, wait_for,
};
use crate::jobs::Details;
use crate::ops::instance::{InstanceStart, InstanceStop};
use crate::ops::pkg::bundle::PkgBundle;
use crate::ops::pkg::fetch::PkgFetch;
use crate::ops::pkg::install::PkgInstall;
use crate::ops::pkg::install::update::PkgUpdate;
use crate::ops::pkg::remove::PkgRemove;
use crate::ops::pkg::repo::add::PkgRepoAdd;
use crate::ops::pkg::repo::remove::PkgRepoRemove;
use crate::ops::pkg::secret::PkgSecretSet;
use crate::ops::users::{
    UsersFlush, UsersGroupAdd, UsersGroupEdit, UsersLock, UsersMembership, UsersPassword,
    UsersUnlock, UsersUserAdd, UsersUserEdit,
};
use crate::ops::{CancelClass, Change, Plan, packaged};
use crate::system::Host;
use crate::{Error, Result};
use serde::Deserialize;
use std::path::Path;

/// How a stored job of one change is run: [`run_as`] of that change.
type Runner =
    fn(&str, &Details, &Host, &dyn JobBook, Tell<'_>, Option<&Path>, Locking<'_>) -> Result<Ended>;

/// One change a core job can run: its operation name, how it is run, and the class of its steps that name none.
struct Entry {
    name: &'static str,
    runner: Runner,
    cancel: CancelClass,
}

/// The entry of the change `C`.
const fn entry<C: Change>() -> Entry {
    Entry {
        name: C::DECLARATION.name,
        runner: run_as::<C>,
        cancel: C::CHANGE.cancel,
    }
}

/// The changes a core job can run, by operation name.
const CHANGES: &[Entry] = &[
    entry::<InstanceStart>(),
    entry::<InstanceStop>(),
    entry::<PkgFetch>(),
    entry::<PkgBundle>(),
    entry::<PkgRemove>(),
    entry::<PkgSecretSet>(),
    entry::<PkgRepoAdd>(),
    entry::<PkgRepoRemove>(),
    entry::<PkgInstall>(),
    entry::<PkgUpdate>(),
    entry::<UsersLock>(),
    entry::<UsersUnlock>(),
    entry::<UsersFlush>(),
    entry::<UsersMembership>(),
    entry::<UsersUserEdit>(),
    entry::<UsersGroupEdit>(),
    entry::<UsersPassword>(),
    entry::<UsersUserAdd>(),
    entry::<UsersGroupAdd>(),
];

/// The changes of the runner's tests.
#[cfg(test)]
const TEST_CHANGES: &[Entry] = &[
    entry::<super::fake::ScriptedChange>(),
    entry::<super::fake::PasswordChange>(),
];

#[cfg(not(test))]
fn test_changes() -> &'static [Entry] {
    &[]
}

#[cfg(test)]
fn test_changes() -> &'static [Entry] {
    TEST_CHANGES
}

fn entry_of(operation: &str) -> Option<&'static Entry> {
    CHANGES
        .iter()
        .chain(test_changes())
        .find(|entry| entry.name == operation)
}

/// The class a change declares for its steps that name none: what counts before the first step of a job (JR18). None for an
/// operation that is no change.
pub fn declared_cancel(operation: &str) -> Option<CancelClass> {
    entry_of(operation).map(|entry| entry.cancel)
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
    tell: Tell<'_>,
    credentials: Option<&Path>,
    locking: Locking<'_>,
) -> Result<Ended> {
    let operation = details.operation.as_str();
    let Some(runner) = runner_of(operation) else {
        let Some(packaged) = packaged::find(host, operation)? else {
            return Err(Error::refused(format!("no change is called {operation}")));
        };
        return packaged::run(&packaged, job, details, host, book, tell, &locking);
    };
    runner(job, details, host, book, tell, credentials, locking)
}

fn runner_of(operation: &str) -> Option<Runner> {
    entry_of(operation).map(|entry| entry.runner)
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
    let events = LogEvents { host };
    let Some(details) = book.store.load_details(job)? else {
        return Err(unstarted(
            book,
            &events,
            job,
            format!("job {job} has no details"),
        ));
    };
    if runner_of(&details.operation).is_none()
        && packaged::find(host, &details.operation)?.is_none()
    {
        let text = format!("no change is called {}", details.operation);
        return Err(unstarted(book, &events, job, text));
    }
    let source = book.store.load(job)?.source;
    let locking = Locking {
        locker,
        wait: wait_for(source.as_deref()),
    };
    let tell = Tell {
        signals: &LiveSignals { host },
        events: &events,
    };
    run_stored(job, &details, host, &book, tell, credentials, locking)
}

/// The refusal `text`, after the job was ended unstarted when it is a queued core job.
fn unstarted(book: StoreBook<'_>, events: &dyn JobEvents, job: &str, text: String) -> Error {
    let error = Error::refused(text);
    // Not a queued core job, or its record cannot be written: the refusal is the line to show, the record stays as it is and no
    // event is written. The key is in the input, which cannot be read here.
    if book.end_unstarted(job, &error).is_ok()
        && events.send(&JobEvent::unstarted(job, None)).is_err()
    {
        // an event that cannot be written changes nothing: the refusal is still the line to show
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
    tell: Tell<'_>,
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
            run_change::<C>(job, &input, &plan, host, book, tell, &with)
        }
        Err(cause) => {
            book.begin(job)?;
            // the key is in the input, which does not fit
            let events = tell.events;
            let mut problems: Vec<Error> = events
                .send(&JobEvent::running(job, None))
                .err()
                .into_iter()
                .collect();
            let error = Error::failed(format!(
                "job {job}: the stored input does not fit {}",
                C::DECLARATION.name
            ))
            .because(cause);
            let outcome = Outcome::Failed(error);
            match book.end(job, &outcome) {
                Ok(state) => {
                    let event = JobEvent::ended_in(job, None, &outcome, &state);
                    problems.extend(events.send(&event).err());
                }
                Err(not_ended) => problems.push(not_ended),
            }
            Ok(Ended { outcome, problems })
        }
    }
}

#[cfg(test)]
mod tests;
