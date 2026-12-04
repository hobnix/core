//! One run of a queued job: begin, read the facts again, apply, end, signal (OP10, OP12, JR20).

use super::context::Context;
use super::{Credentials, JobBook, Outcome, Signals, refresh_resources};
use crate::ops::{Change, Plan, Target};
use crate::system::Host;
use crate::{Error, Result};

/// What a run did: the outcome, and the writes or signals that failed on the way (JR20: they stop no job; the caller logs them).
#[derive(Debug)]
pub struct Ended {
    /// How the job ended.
    pub outcome: Outcome,
    /// The record writes, cancel reads and signals that failed, in the order they failed.
    pub problems: Vec<Error>,
}

/// Runs the queued job `job` of change `C` with `input` and the plan stored at its start; `apply` may read `credentials`.
///
/// # Errors
///
/// Only when the job cannot begin (`JobBook::begin`): then nothing ran and no signal went out.
pub fn run_change<C: Change>(
    job: &str,
    input: &C::Input,
    stored: &Plan<C::Facts>,
    host: &Host,
    book: &dyn JobBook,
    signals: &dyn Signals,
    credentials: &Credentials,
) -> Result<Ended> {
    book.begin(job)?;
    let (outcome, mut problems) = outcome_of::<C>(job, input, stored, host, (book, credentials));
    // Save first, signal second: a reader that follows the signal finds the end.
    if let Err(error) = book.end(job, &outcome) {
        problems.push(error);
    }
    if let Err(error) = send_refresh(&C::targets(input), signals) {
        problems.push(error);
    }
    Ok(Ended { outcome, problems })
}

/// Plans again and applies when the facts still hold.
fn outcome_of<C: Change>(
    job: &str,
    input: &C::Input,
    stored: &Plan<C::Facts>,
    host: &Host,
    job_parts: (&dyn JobBook, &Credentials),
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
    (book, credentials): (&dyn JobBook, &Credentials),
) -> (Outcome, Vec<Error>) {
    let mut context = Context::new(job, book, credentials, C::CHANGE.cancel, steps);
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
