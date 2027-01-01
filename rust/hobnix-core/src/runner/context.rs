//! What `apply` sees of its job: steps are written, cancel requests are looked at by class (OP11, JR18, JR20).

use super::{Credentials, JobBook};
use crate::ops::{CancelClass, CredentialName, JobContext};
use crate::{Error, Result, Secret};
use std::fs::File;

/// The job context of one run.
pub(crate) struct Context<'a> {
    job: &'a str,
    book: &'a dyn JobBook,
    credentials: &'a Credentials,
    declared: CancelClass,
    current: CancelClass,
    number: u32,
    of: u32,
    cancelled: bool,
    // Only the first failure of each kind is kept, so that a long loop does not grow memory; `problems` keeps the order they came in.
    problems: Vec<Error>,
    step_failed: bool,
    cancel_read_failed: bool,
    /// The held lock over all instances, when the job has it.
    lock: Option<File>,
}

impl<'a> Context<'a> {
    /// A context for `job`, whose plan has `steps` steps and which may read `credentials`.
    pub(crate) fn new(
        job: &'a str,
        book: &'a dyn JobBook,
        credentials: &'a Credentials,
        declared: CancelClass,
        steps: usize,
    ) -> Context<'a> {
        Context {
            job,
            book,
            credentials,
            declared,
            current: declared,
            number: 0,
            of: u32::try_from(steps).unwrap_or(u32::MAX),
            cancelled: false,
            problems: Vec::new(),
            step_failed: false,
            cancel_read_failed: false,
            lock: None,
        }
    }

    /// Keeps the held lock over all instances for `apply`.
    pub(crate) fn hold(&mut self, lock: Option<File>) {
        self.lock = lock;
    }

    /// Whether a cancel request ended the job.
    pub(crate) fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    /// The writes and reads that failed, the first of each kind, in the order they failed.
    pub(crate) fn into_problems(self) -> Vec<Error> {
        self.problems
    }

    /// Whether somebody asked the job to stop. A read that fails answers no, as `hs_job_cancelled` does.
    fn requested(&mut self) -> bool {
        match self.book.cancel_requested(self.job) {
            Ok(requested) => requested,
            Err(error) => {
                if !self.cancel_read_failed {
                    self.cancel_read_failed = true;
                    self.problems.push(error);
                }
                false
            }
        }
    }

    /// Writes the step into the record; a record that cannot be written stops no job (JR20).
    fn write_step(&mut self, text: &str) {
        let written = self
            .book
            .step(self.job, self.number, self.of, self.current, text);
        if let Err(error) = written
            && !self.step_failed
        {
            self.step_failed = true;
            self.problems.push(error);
        }
    }

    /// Ends the job at the request to cancel.
    fn stop(&mut self) -> Result<()> {
        self.cancelled = true;
        Err(Error::refused("stopped at the request to cancel"))
    }
}

impl JobContext for Context<'_> {
    fn step(&mut self, text: &str, cancel: Option<CancelClass>) -> Result<()> {
        // OP11: a request during a `now` step ends the job at once, so the running step's class counts at its end, not only the
        // next one's; else a `never` step after it would carry the job to its end.
        let running = self.current;
        self.current = cancel.unwrap_or(self.declared);
        let may_stop = running == CancelClass::Now || self.current == CancelClass::Now;
        if may_stop && self.requested() {
            return self.stop();
        }
        self.number = self.number.saturating_add(1);
        self.of = self.of.max(self.number);
        self.write_step(text);
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        // A step of class `never` does not look at requests: it runs to its end.
        if self.current != CancelClass::Never && self.requested() {
            return self.stop();
        }
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        self.credentials.get(name)
    }

    fn instances_lock(&self) -> Option<&File> {
        self.lock.as_ref()
    }
}
