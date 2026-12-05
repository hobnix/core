//! The real job book and desk: today's record files (`jobs::Store`).

use super::{JobBook, JobDesk, Outcome, StopBook};
use crate::jobs::{Claimed, Details, NewJob, Store, now_whole_seconds};
use crate::ops::CancelClass;
use crate::system::socket::PokeWord;
use crate::system::{Host, UnitName};
use crate::{Error, Result};

/// The record files as the runner's [`JobBook`] and [`JobDesk`]. Every write counts the change counter `reads:jobs-records` up
/// through the scripts of `host`, as job-record.py and lib/job.sh do, so that the web interface reads the records again.
#[derive(Debug, Clone, Copy)]
pub struct StoreBook<'a> {
    /// Where the records are.
    pub store: &'a Store,
    /// Whose scripts count the change counter up.
    pub host: &'a Host,
}

impl StoreBook<'_> {
    /// Counts `reads:jobs-records` up after a write that succeeded, as job-record.py does, pokes `hobnixd` (ADR 0041), and returns
    /// what the write gave.
    fn written<T>(self, result: Result<T>) -> Result<T> {
        if result.is_ok() {
            if self.host.scripts().bump_job_records().is_err() {
                // best effort, as job-record.py: a counter that was not counted up stops no job; the next read finds the record
            }
            // best effort too: a lost poke is found by the daemon's periodic look, and never fails the job
            self.host.poke_daemon(PokeWord::Jobs);
        }
        result
    }
}

impl JobBook for StoreBook<'_> {
    /// Reading the state and setting it are two steps: a second `hobnix job run` of the same job in between is not stopped here. Two
    /// units of one job cannot run, as the unit is named after the job.
    fn begin(&self, job: &str) -> Result<()> {
        let record = self.store.load(job)?;
        if record.state.as_deref() != Some("queued") {
            return Err(Error::refused(format!("job {job} is not queued")));
        }
        self.written(self.store.run(job))
    }

    fn step(&self, job: &str, number: u32, of: u32, cancel: CancelClass, text: &str) -> Result<()> {
        self.written(self.store.step_of_class(
            job,
            i64::from(number),
            i64::from(of),
            text,
            cancel.word(),
        ))
    }

    /// The request is the record's `cancel` key (N4).
    fn cancel_requested(&self, job: &str) -> Result<bool> {
        Ok(self.store.load(job)?.cancel.is_some())
    }

    /// The state is read back: `finish` with exit 1 honours a stop request, so only the record knows whether it says `cancelled`.
    fn end(&self, job: &str, outcome: &Outcome) -> Result<String> {
        self.written(self.end_as(job, outcome))?;
        Ok(self.store.load(job)?.state.unwrap_or_default())
    }
}

impl StoreBook<'_> {
    /// The end of `job` as `outcome` says, without the count.
    fn end_as(self, job: &str, outcome: &Outcome) -> Result<()> {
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
        self.written(self.store.request_cancel(job, by, safe))
    }

    fn withdraw(&self, job: &str) -> Result<()> {
        self.written(self.store.uncancel(job))
    }

    /// Counts up only when a record ended.
    fn stopped(&self, job: &str) -> Result<bool> {
        match self.store.stopped(job) {
            Ok(false) => Ok(false),
            ended => self.written(ended),
        }
    }
}

impl JobDesk for StoreBook<'_> {
    fn existing(&self, details: &Details) -> Result<Option<String>> {
        self.store.find_core_job(details)
    }

    /// A claim that found the job of its request id wrote nothing and counts nothing up.
    fn claim(&self, job: &NewJob<'_>, details: &Details) -> Result<Claimed> {
        match self.store.claim_core_job(job, details) {
            Ok(Claimed::Existing(id)) => Ok(Claimed::Existing(id)),
            claimed => self.written(claimed),
        }
    }

    fn set_unit(&self, job: &str, unit: &UnitName) -> Result<()> {
        self.written(self.store.set_unit(job, unit.as_str()))
    }

    /// The record says only that the job could not be started; the caller has the error itself.
    fn end_unstarted(&self, job: &str, _error: &Error) -> Result<()> {
        self.written(
            self.store
                .end_unstarted(job, "the job could not be started"),
        )
    }

    /// Counts up only when a record ended.
    fn end_if_cut_off(&self, job: &str, unit_alive: bool) -> Result<bool> {
        match self
            .store
            .end_cut_off_start(job, unit_alive, now_whole_seconds())
        {
            Ok(false) => Ok(false),
            ended => self.written(ended),
        }
    }

    fn overdue_starts(&self) -> Result<Vec<String>> {
        Ok(self.store.overdue_core_starts(now_whole_seconds()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::test_support::TemporaryDirectory;
    use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
    use crate::system::socket::{PokeSocket, Received};
    use std::time::Duration;

    #[test]
    fn a_write_pokes_the_daemon_and_a_failed_write_or_a_lost_poke_does_not_matter() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let sockets = crate::db::tests::TempDir::new("store-book-poke");
        let path = sockets.0.join("hobnixd").join("poke.sock");
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        )
        .with_daemon_socket(path.clone());
        let book = StoreBook {
            store: &store,
            host: &host,
        };
        let job = NewJob {
            slug: "poke",
            description: "poke",
            source: "cli",
            ..NewJob::default()
        };
        // nobody listening: the write still succeeds
        let id = store.new_record(&job).expect("a record");
        book.set_unit(&id, &UnitName::for_job(&id).expect("a unit"))
            .expect("written without a daemon");
        let socket = PokeSocket::bind(&path, Duration::from_millis(50)).expect("bound");
        book.set_unit(&id, &UnitName::for_job(&id).expect("a unit"))
            .expect("written");
        assert_eq!(
            socket.receive().expect("a poke"),
            Received::Word(PokeWord::Jobs)
        );
        assert!(book.begin("no-such-job").is_err());
        assert_eq!(socket.receive().expect("a look"), Received::Nothing);
    }
}
