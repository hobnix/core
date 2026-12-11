//! The changes of a job's state: run, finish, skip, a stop request and its end (ADR 0038 JR18), cancel and uncancel.

use super::failure::failed;
use super::record::{Cancel, ErrorInfo, Record, non_empty};
use super::store::Store;
use super::timestamp::now_iso;
use crate::Result;

/// The state, end time and error that follow from the exit status. With `honour_request`, an active record that carries a stop
/// request ends `cancelled`, whatever the exit (JR18).
fn end_with_exit(record: &mut Record, exit: i64, honour_request: bool) {
    record.exit = Some(exit);
    record.waiting = None;
    if matches!(record.state.as_deref(), Some("cancelled" | "skipped")) {
        // a cancel stays cancelled, a skip stays skipped (exit 0, no error)
        if record.ended.as_deref().is_none_or(str::is_empty) {
            record.ended = Some(now_iso());
        }
    } else if honour_request && record.is_active() && record.cancel.is_some() {
        record.ended = Some(now_iso());
        record.state = Some("cancelled".to_string());
        record.error = None;
    } else if exit == 0 {
        record.ended = Some(now_iso());
        record.state = Some("ok".to_string());
        record.error = None;
    } else {
        record.ended = Some(now_iso());
        record.state = Some("failed".to_string());
        record.error = Some(ErrorInfo {
            category: "exit".to_string(),
            message: format!("exit status {exit}"),
            ..Default::default()
        });
    }
}

impl Store {
    /// The job has started: state `running`, whatever the state was.
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back.
    pub fn run(&self, id: &str) -> Result<()> {
        self.update(id, |record| {
            record.state = Some("running".to_string());
            record.started = Some(now_iso());
            Ok(())
        })
    }

    /// `finish`: a cancelled or skipped record stays as it is (the exit is stored, `ended` and `cancel` stay); an active record with a
    /// stop request ends `cancelled`, whatever the exit (the request stays).
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back; the stamps and the lock file stay then.
    pub fn finish(&self, id: &str, exit: i64) -> Result<()> {
        self.finish_as(id, exit, true)
    }

    /// `finish` without the stop request: a core job that ended well before it reached the point where it would stop ends `ok`; the
    /// request stays in the record.
    ///
    /// # Errors
    /// As [`Store::finish`].
    pub fn finish_keeping_request(&self, id: &str, exit: i64) -> Result<()> {
        self.finish_as(id, exit, false)
    }

    fn finish_as(&self, id: &str, exit: i64, honour_request: bool) -> Result<()> {
        self.update(id, |record| {
            end_with_exit(record, exit, honour_request);
            Ok(())
        })?;
        self.remove_stamps_and_lock(id);
        Ok(())
    }

    /// `skip`: a job that found the same work running ends as skipped (exit 0, the message in `result.message`). Not an error.
    ///
    /// # Errors
    /// `Failed` for a job that has ended already, and when the record cannot be locked, read or written back.
    pub fn skip(&self, id: &str, message: &str) -> Result<()> {
        self.update(id, |record| {
            if !record.is_active() {
                return Err(failed("job has ended already"));
            }
            record.state = Some("skipped".to_string());
            record.exit = Some(0);
            record.ended = Some(now_iso());
            record.waiting = None;
            record.error = None;
            let mut result = serde_json::Map::new();
            result.insert(
                "message".to_string(),
                serde_json::Value::String(message.to_string()),
            );
            record.result = Some(serde_json::Value::Object(result));
            Ok(())
        })
    }

    /// `request-cancel` (JR18): note that `by` (empty: nobody named) asked the active job to stop, and whether it may be stopped
    /// safely. State, `ended` and `error` stay until the job has stopped; a second request keeps the first one's time and name.
    ///
    /// # Errors
    /// `Failed` for a job that has ended already, and when the record cannot be locked, read or written back.
    pub fn request_cancel(&self, id: &str, by: &str, safe: bool) -> Result<()> {
        self.locked(id, || {
            let mut record = self.load(id)?;
            if !record.is_active() {
                return Err(failed("job already finished"));
            }
            if record.cancel.is_some() {
                return Ok(());
            }
            record.cancel = Some(Cancel {
                requested_by: non_empty(by),
                at: now_iso(),
                safe,
                ..Default::default()
            });
            self.save(&record)
        })
    }

    /// `stopped`: the unit of the job is gone, so an active record ends `cancelled` (with a request of nobody named, not safe, when
    /// it had none). True when it changed the state; an ended record stays as it is.
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back.
    pub fn stopped(&self, id: &str) -> Result<bool> {
        self.locked(id, || {
            let mut record = self.load(id)?;
            if !record.is_active() {
                return Ok(false);
            }
            let at = now_iso();
            record.state = Some("cancelled".to_string());
            record.waiting = None;
            record.ended = Some(at.clone());
            record.error = None;
            if record.cancel.is_none() {
                record.cancel = Some(Cancel {
                    at,
                    ..Default::default()
                });
            }
            self.save(&record)?;
            Ok(true)
        })
    }

    /// Old word, nothing in this repo calls it after #1339 step 7 (kept one release, ADR 0001). Mark an active job as cancelled and
    /// note who asked (`by`, empty: nobody named) and whether the job may be stopped safely. Only the record changes: stopping the
    /// unit is the caller's work. The runner's end of a cancelled core job uses it too.
    ///
    /// # Errors
    /// `Failed` for a job that has ended already, and when the record cannot be locked, read or written back.
    pub fn cancel(&self, id: &str, by: &str, safe: bool) -> Result<()> {
        self.update(id, |record| {
            if !record.is_active() {
                return Err(failed("job already finished"));
            }
            let at = now_iso();
            record.state = Some("cancelled".to_string());
            record.waiting = None;
            record.ended = Some(at.clone());
            record.error = None;
            record.cancel = Some(Cancel {
                requested_by: non_empty(by),
                at,
                safe,
                ..Default::default()
            });
            Ok(())
        })
    }

    /// `uncancel`: the stop of the unit failed; the job still runs, so its stop request is taken back. A record an older release
    /// marked cancelled (no exit yet) says running again.
    ///
    /// # Errors
    /// `Failed` for a job that has neither a request nor the state `cancelled`, or has an exit status already, and when the record
    /// cannot be locked, read or written back.
    pub fn uncancel(&self, id: &str) -> Result<()> {
        self.update(id, |record| {
            if record.exit.is_none() && record.is_active() && record.cancel.is_some() {
                record.cancel = None;
                return Ok(());
            }
            if record.state.as_deref() != Some("cancelled") || record.exit.is_some() {
                return Err(failed("job is not cancelled, or it ended already"));
            }
            let state = if record.started.is_some() {
                "running"
            } else {
                "queued"
            };
            record.state = Some(state.to_string());
            record.ended = None;
            record.cancel = None;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::jobs::test_support::{TemporaryDirectory, new_job, read_file};

    #[test]
    fn uncancel_puts_the_record_back() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-un-0320");
        store.run(&id).unwrap();
        store.cancel(&id, "bob", true).unwrap();
        store.uncancel(&id).unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("running"));
        assert!(record.ended.is_none() && record.cancel.is_none());
        assert!(store.uncancel(&id).is_err());
    }

    #[test]
    fn cancel_finish_and_find_unit() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-gc-0320");
        assert_eq!(store.find_unit("hs-job-gc-0320.service").unwrap(), id);
        assert_eq!(store.find_unit("hs-job-gc-0320").unwrap(), id);
        assert_eq!(
            store.find_unit("other").unwrap_err().to_string(),
            "no running job record for other"
        );
        assert!(!store.is_cancelled(&id).unwrap());
        store.cancel(&id, "bob", true).unwrap();
        assert!(store.is_cancelled(&id).unwrap());
        let ended = store.load(&id).unwrap().ended;
        assert!(ended.is_some());
        store.finish(&id, 143).unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("cancelled"));
        assert_eq!(record.exit, Some(143));
        assert_eq!(record.ended, ended);
        let cancel = record.cancel.unwrap();
        assert_eq!(cancel.requested_by.as_deref(), Some("bob"));
        assert!(cancel.safe);
        assert_eq!(
            store.cancel(&id, "bob", true).unwrap_err().to_string(),
            "job already finished"
        );
        assert!(store.find_unit("hs-job-gc-0320").is_err());
    }

    #[test]
    fn a_request_keeps_the_state_and_the_first_asker() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-rq-0320");
        store.run(&id).unwrap();
        store.request_cancel(&id, "bob", false).unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("running"));
        assert!(record.ended.is_none());
        let first = record.cancel.unwrap();
        assert_eq!(first.requested_by.as_deref(), Some("bob"));
        assert!(!first.safe);
        assert!(store.is_cancelled(&id).unwrap());
        store.request_cancel(&id, "carol", true).unwrap();
        assert_eq!(store.load(&id).unwrap().cancel, Some(first));
        store.finish(&id, 0).unwrap();
        assert_eq!(
            store
                .request_cancel(&id, "bob", true)
                .unwrap_err()
                .to_string(),
            "job already finished"
        );
    }

    #[test]
    fn finish_after_a_request_ends_cancelled_whatever_the_exit() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        for exit in [143, 0] {
            let id = new_job(&store, &format!("hs-job-fr-{exit}"));
            store.run(&id).unwrap();
            store.request_cancel(&id, "bob", true).unwrap();
            store.finish(&id, exit).unwrap();
            let record = store.load(&id).unwrap();
            assert_eq!(record.state.as_deref(), Some("cancelled"));
            assert_eq!(record.exit, Some(exit));
            assert!(record.ended.is_some() && record.error.is_none());
            assert!(record.cancel.is_some());
        }
    }

    #[test]
    fn finish_keeping_request_ends_ok_and_keeps_the_key() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-fk-0320");
        store.run(&id).unwrap();
        store.request_cancel(&id, "bob", true).unwrap();
        store.finish_keeping_request(&id, 0).unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("ok"));
        assert!(record.cancel.is_some());
        assert!(!store.is_cancelled(&id).unwrap());
    }

    #[test]
    fn stopped_ends_an_active_record_once() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-st-0320");
        store.run(&id).unwrap();
        assert!(store.stopped(&id).unwrap());
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("cancelled"));
        let cancel = record.cancel.unwrap();
        assert!(cancel.requested_by.is_none() && !cancel.safe);
        assert_eq!(Some(cancel.at), record.ended);
        assert!(!store.stopped(&id).unwrap());
        let asked = new_job(&store, "hs-job-st-0330");
        store.run(&asked).unwrap();
        store.request_cancel(&asked, "bob", true).unwrap();
        assert!(store.stopped(&asked).unwrap());
        let kept = store.load(&asked).unwrap().cancel.unwrap();
        assert_eq!(kept.requested_by.as_deref(), Some("bob"));
    }

    #[test]
    fn uncancel_takes_a_request_back() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-ur-0320");
        store.run(&id).unwrap();
        store.request_cancel(&id, "bob", true).unwrap();
        store.uncancel(&id).unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("running"));
        assert!(record.cancel.is_none());
        assert!(!store.is_cancelled(&id).unwrap());
        assert!(store.uncancel(&id).is_err());
    }

    #[test]
    fn a_skipped_job_stays_skipped() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-2");
        store.skip(&id, "Already running").unwrap();
        assert!(store.skip(&id, "again").is_err());
        store.finish(&id, 1).unwrap();
        let text = read_file(&store, &id);
        assert!(text.contains("\"state\": \"skipped\""));
        assert!(text.contains("\"exit\": 1"));
        assert!(text.contains("\"message\": \"Already running\""));
    }
}
