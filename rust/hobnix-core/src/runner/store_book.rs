//! The real job book and desk: today's record files (`jobs::Store`).

use super::{JobBook, JobDesk, Outcome, StopBook};
use crate::jobs::{Claimed, Details, NewJob, Store, now_whole_seconds};
use crate::ops::CancelClass;
use crate::system::UnitName;
use crate::{Error, Result};

/// The record files as the runner's [`JobBook`] and [`JobDesk`].
#[derive(Debug, Clone, Copy)]
pub struct StoreBook<'a> {
    /// Where the records are.
    pub store: &'a Store,
}

impl JobBook for StoreBook<'_> {
    /// Reading the state and setting it are two steps: a second `hobnix job run` of the same job in between is not stopped here. Two
    /// units of one job cannot run, as the unit is named after the job.
    fn begin(&self, job: &str) -> Result<()> {
        let record = self.store.load(job)?;
        if record.state.as_deref() != Some("queued") {
            return Err(Error::refused(format!("job {job} is not queued")));
        }
        self.store.run(job)
    }

    fn step(&self, job: &str, number: u32, of: u32, cancel: CancelClass, text: &str) -> Result<()> {
        self.store
            .step_of_class(job, i64::from(number), i64::from(of), text, cancel.word())
    }

    /// The request is the record's `cancel` key (N4).
    fn cancel_requested(&self, job: &str) -> Result<bool> {
        Ok(self.store.load(job)?.cancel.is_some())
    }

    fn end(&self, job: &str, outcome: &Outcome) -> Result<()> {
        match outcome {
            // a job that ended well before it reached the point where it would stop is `ok`; the request stays in the record
            Outcome::Done => self.store.finish_keeping_request(job, 0),
            Outcome::Failed(error) => self.end_with_error(job, "failed", error),
            Outcome::Refused(error) => self.end_with_error(job, "refused", error),
            Outcome::Skipped(reason) => {
                self.store.skip(job, reason)?;
                self.end_kept(job)
            }
            Outcome::Cancelled => {
                let request = self.store.load(job)?.cancel;
                let by = request
                    .as_ref()
                    .and_then(|cancel| cancel.requested_by.clone())
                    .unwrap_or_else(|| "-".to_string());
                let safe = request.is_some_and(|cancel| cancel.safe);
                self.store.cancel(job, &by, safe)?;
                self.end_kept(job)
            }
        }
    }
}

impl StoreBook<'_> {
    /// Exit 0 for a job that was skipped or cancelled: `finish` keeps that state and removes the stamps and the lock file, as at
    /// every other end.
    fn end_kept(self, job: &str) -> Result<()> {
        self.store.finish(job, 0)
    }

    /// Exit 1, then the error: `finish` writes the error of the exit status, which this one replaces.
    fn end_with_error(self, job: &str, category: &str, error: &Error) -> Result<()> {
        self.store.finish(job, 1)?;
        self.store
            .set_error(job, category, &error.to_string(), None)
    }
}

impl StopBook for StoreBook<'_> {
    /// A core job is one with details; the class word is the one its running step wrote (`step.cancel`).
    fn class(&self, job: &str) -> Result<Option<(String, Option<String>, UnitName)>> {
        let Some(details) = self.store.load_details(job)? else {
            return Ok(None);
        };
        let record = self.store.load(job)?;
        if !matches!(
            record.state.as_deref(),
            Some("queued" | "running" | "waiting")
        ) {
            return Ok(None);
        }
        let word = record
            .step
            .and_then(|step| step.extra.get("cancel").cloned())
            .map(|value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string)
            });
        Ok(Some((details.operation, word, UnitName::for_job(job)?)))
    }

    fn core_jobs(&self) -> Result<Vec<String>> {
        self.store.core_job_ids()
    }

    fn request(&self, job: &str, by: &str, safe: bool) -> Result<()> {
        self.store.request_cancel(job, by, safe)
    }

    fn withdraw(&self, job: &str) -> Result<()> {
        self.store.uncancel(job)
    }

    fn stopped(&self, job: &str) -> Result<bool> {
        self.store.stopped(job)
    }
}

impl JobDesk for StoreBook<'_> {
    fn existing(&self, details: &Details) -> Result<Option<String>> {
        self.store.find_core_job(details)
    }

    fn claim(&self, job: &NewJob<'_>, details: &Details) -> Result<Claimed> {
        self.store.claim_core_job(job, details)
    }

    fn set_unit(&self, job: &str, unit: &UnitName) -> Result<()> {
        self.store.set_unit(job, unit.as_str())
    }

    /// The record says only that the job could not be started; the caller has the error itself.
    fn end_unstarted(&self, job: &str, _error: &Error) -> Result<()> {
        self.store
            .end_unstarted(job, "the job could not be started")
    }

    fn end_if_cut_off(&self, job: &str, unit_alive: bool) -> Result<bool> {
        self.store
            .end_cut_off_start(job, unit_alive, now_whole_seconds())
    }

    fn overdue_starts(&self) -> Result<Vec<String>> {
        Ok(self.store.overdue_core_starts(now_whole_seconds()))
    }
}
