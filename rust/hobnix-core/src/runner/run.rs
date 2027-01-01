//! One run of a queued job: begin, take the locks, read the facts again, apply, end, give the locks back, signal, push (OP10, OP12,
//! JR6, JR20, JR23, N3).

use super::context::Context;
use super::{
    Credentials, JobBook, JobEvent, JobEvents, Locking, Outcome, Signals, lock_set,
    refresh_resources,
};
use crate::locks::{Busy, Label, PoolChange, Wait};
use crate::ops::{Access, Change, Plan, Resource, Target};
use crate::system::{Host, UnitName};
use crate::{Error, Result};
use std::error::Error as _;
use std::fmt;
use std::fs::File;

/// What a run is given besides its job: the passwords of its unit and how it takes its locks.
#[derive(Debug, Clone, Copy)]
pub struct RunWith<'a> {
    /// The passwords `apply` may read.
    pub credentials: &'a Credentials,
    /// The locker and the wait.
    pub locking: Locking<'a>,
}

/// What a run did: the outcome, and the writes or signals that failed on the way (JR20: they stop no job; the caller logs them).
#[derive(Debug)]
pub struct Ended {
    /// How the job ended.
    pub outcome: Outcome,
    /// The record writes, cancel reads and signals that failed, in the order they failed.
    pub problems: Vec<Error>,
}

/// Runs the queued job `job` of change `C` with `input` and the plan stored at its start. Once begun, the job takes the locks of the
/// targets it changes (JR6) and holds them through apply and its end; a lock that stays taken ends it before anything changed (N3).
/// `apply` may read the passwords of `with`.
///
/// # Errors
///
/// Only when the job cannot begin (`JobBook::begin`): then nothing ran, no lock was taken and no signal went out.
pub fn run_change<C: Change>(
    job: &str,
    input: &C::Input,
    stored: &Plan<C::Facts>,
    host: &Host,
    book: &dyn JobBook,
    tell: Tell<'_>,
    with: &RunWith<'_>,
) -> Result<Ended> {
    let task = Task {
        name: C::DECLARATION.name,
        summary: C::DECLARATION.summary,
        key: C::row_key(input),
        targets: C::targets(input),
        is_push_on_success: C::CHANGE.push_on_success,
    };
    drive(job, &task, book, tell, &with.locking, |lock| {
        let parts = (book, with.credentials, lock);
        outcome_of::<C>(job, input, stored, host, parts)
    })
}

/// What a run needs to know of the job beside the work itself.
pub(crate) struct Task<'a> {
    /// The operation's name.
    pub(crate) name: &'a str,
    /// One English line, for the success push.
    pub(crate) summary: &'a str,
    /// The row key of the record.
    pub(crate) key: Option<String>,
    /// The resources: locks and refreshes come from the ones that change.
    pub(crate) targets: Vec<Target>,
    pub(crate) is_push_on_success: bool,
}

/// One run of a queued job around its `work`: begin, lock, end, events, refresh and push (OP10, OP12, JR6, JR23, N3).
///
/// # Errors
///
/// Only when the job cannot begin.
pub(crate) fn drive(
    job: &str,
    task: &Task<'_>,
    book: &dyn JobBook,
    tell: Tell<'_>,
    locking: &Locking<'_>,
    work: impl FnOnce(Option<File>) -> (Outcome, Vec<Error>),
) -> Result<Ended> {
    book.begin(job)?;
    let key = task.key.as_deref();
    let mut problems = Vec::new();
    // ADR 0005 rule 9: the event follows its record write, and one that cannot be written changes nothing of the job
    if let Err(error) = tell.events.send(&JobEvent::running(job, key)) {
        problems.push(error);
    }
    let targets = &task.targets;
    let label = label_of(job, task.name);
    let (held, outcome) = match locking
        .locker
        .take(&lock_set(targets), &label, locking.wait)
    {
        Ok(held) => {
            let (outcome, applied) = work(held.instances_lock());
            problems.extend(applied);
            (Some(held), outcome)
        }
        Err(error) => (None, not_locked(error, locking.wait)),
    };
    // Save first, signal second: a reader that follows the signal finds the end.
    let saved = book.end(job, &outcome);
    // the locks go back before the signal: a reader that follows it may take them
    drop(held);
    match saved {
        // no end in the record, no end event (as lib/job.sh)
        Err(error) => problems.push(error),
        Ok(state) => {
            let event = JobEvent::ended_in(job, key, &outcome, &state);
            if let Err(error) = tell.events.send(&event) {
                problems.push(error);
            }
        }
    }
    if let Err(error) = send_refresh(targets, tell.signals) {
        problems.push(error);
    }
    // JR23: a long job that ended well tells the person; last, so the record, the locks and the live state are already right
    if let Err(error) = push_done(&outcome, task, tell.signals) {
        problems.push(error);
    }
    Ok(Ended { outcome, problems })
}

/// Where a run tells others about itself: the refresh signals ("read this again", never a value) and the job's `job.*` events
/// (what happened to it).
#[derive(Clone, Copy)]
pub struct Tell<'a> {
    /// The refresh signals and the success push.
    pub signals: &'a dyn Signals,
    /// The event log.
    pub events: &'a dyn JobEvents,
}

/// Neither part has a debug form.
impl fmt::Debug for Tell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tell").finish_non_exhaustive()
    }
}

/// The label of the job's locks: its unit and id, and the name of its change, which a refused command names.
fn label_of(job: &str, what: &str) -> Label {
    Label {
        unit: UnitName::for_job(job)
            .ok()
            .map(|unit| unit.as_str().to_string()),
        job: Some(job.to_string()),
        what: what.to_string(),
    }
}

/// The end of a job whose locks could not be taken, decided by the type of the cause and never by its text: a pool change skips a
/// timer job; a lock still taken refuses a person's job at once (N3) and fails a timer job after its wait; anything else failed.
fn not_locked(error: Error, wait: Wait) -> Outcome {
    let cause = error.source();
    if cause.is_some_and(<dyn std::error::Error + 'static>::is::<PoolChange>) {
        return Outcome::Skipped(error.message().to_string());
    }
    let is_busy = cause.is_some_and(<dyn std::error::Error + 'static>::is::<Busy>);
    if is_busy && !matches!(wait, Wait::Timer(_)) {
        return Outcome::Refused(error);
    }
    Outcome::Failed(error)
}

/// What `apply` gets of its job: the book, the passwords and the held lock over all instances.
type JobParts<'a> = (&'a dyn JobBook, &'a Credentials, Option<File>);

/// Plans again and applies when the facts still hold.
fn outcome_of<C: Change>(
    job: &str,
    input: &C::Input,
    stored: &Plan<C::Facts>,
    host: &Host,
    job_parts: JobParts<'_>,
) -> (Outcome, Vec<Error>) {
    let fresh = match C::plan(input, host) {
        Ok(fresh) => fresh,
        Err(error) => return (Outcome::Failed(error), Vec::new()),
    };
    if fresh.facts != stored.facts {
        // The facts may name disks or paths; the text says only that they changed.
        let error = Error::refused(format!(
            "{}: the system changed since the plan, so nothing was changed; start it again to see the new plan",
            C::DECLARATION.name
        ));
        return (Outcome::Refused(error), Vec::new());
    }
    apply::<C>(job, input, stored.steps.len(), host, job_parts)
}

/// Applies the change; an error after a cancel request is the cancel, decided by the flag and never by the text.
fn apply<C: Change>(
    job: &str,
    input: &C::Input,
    steps: usize,
    host: &Host,
    (book, credentials, lock): JobParts<'_>,
) -> (Outcome, Vec<Error>) {
    let mut context = Context::new(job, book, credentials, C::CHANGE.cancel, steps);
    context.hold(lock);
    let outcome = match C::apply(input, &mut context, host) {
        Ok(()) => Outcome::Done,
        Err(_) if context.was_cancelled() => Outcome::Cancelled,
        Err(error) => Outcome::Failed(error),
    };
    (outcome, context.into_problems())
}

/// Sends one refresh for the changed resources, none when nothing was changed.
fn send_refresh(targets: &[Target], signals: &dyn Signals) -> Result<()> {
    let resources = refresh_resources(targets);
    if resources.is_empty() {
        return Ok(());
    }
    signals.refresh(&resources)
}

/// The success push: only `Done` of a change that declares it (JR23); quick jobs and every other outcome send none. It names what
/// finished: the change's summary and the instances it changed, the summary alone when it names none.
fn push_done(outcome: &Outcome, task: &Task<'_>, signals: &dyn Signals) -> Result<()> {
    if !task.is_push_on_success || !matches!(outcome, Outcome::Done) {
        return Ok(());
    }
    let mut names: Vec<&str> = task
        .targets
        .iter()
        .filter(|target| target.access == Access::Changes)
        .filter_map(|target| match &target.resource {
            Resource::Instance(name) => Some(name.as_str()),
            Resource::Instances | Resource::Config(_) | Resource::Packages => None,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    let summary = task.summary;
    if names.is_empty() {
        return signals.pushed_done(summary);
    }
    signals.pushed_done(&format!("{summary}: {}", names.join(", ")))
}
