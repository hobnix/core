//! What `apply` sees of its job: steps are written, cancel requests are looked at by class (OP11, JR18, JR20).

use super::JobBook;
use crate::Error;
use crate::Result;
use crate::ops::{CancelClass, JobContext};

/// The job context of one run.
pub(super) struct Context<'a> {
    job: &'a str,
    book: &'a dyn JobBook,
    declared: CancelClass,
    current: CancelClass,
    number: u32,
    of: u32,
    cancelled: bool,
    // Only the first failure of each kind is kept, so that a long loop does not grow memory.
    step_failure: Option<Error>,
    cancel_read_failure: Option<Error>,
}

impl<'a> Context<'a> {
    /// A context for `job`, whose plan has `steps` steps.
    pub(super) fn new(
        job: &'a str,
        book: &'a dyn JobBook,
        declared: CancelClass,
        steps: usize,
    ) -> Context<'a> {
        Context {
            job,
            book,
            declared,
            current: declared,
            number: 0,
            of: u32::try_from(steps).unwrap_or(u32::MAX),
            cancelled: false,
            step_failure: None,
            cancel_read_failure: None,
        }
    }

    /// Whether a cancel request ended the job.
    pub(super) fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    /// The writes and reads that failed: the first of each kind.
    pub(super) fn into_problems(self) -> Vec<Error> {
        [self.step_failure, self.cancel_read_failure]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Whether somebody asked the job to stop. A read that fails answers no, as `hs_job_cancelled` does.
    fn requested(&mut self) -> bool {
        match self.book.cancel_requested(self.job) {
            Ok(requested) => requested,
            Err(error) => {
                self.cancel_read_failure.get_or_insert(error);
                false
            }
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
        self.current = cancel.unwrap_or(self.declared);
        if self.current == CancelClass::Now && self.requested() {
            return self.stop();
        }
        self.number = self.number.saturating_add(1);
        self.of = self.of.max(self.number);
        // A record that cannot be written stops no job (JR20).
        if let Err(error) = self.book.step(self.job, self.number, self.of, text) {
            self.step_failure.get_or_insert(error);
        }
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        // A step of class `never` does not look at requests: it runs to its end.
        if self.current != CancelClass::Never && self.requested() {
            return self.stop();
        }
        Ok(())
    }
}
