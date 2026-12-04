//! The unit of a core job (ADR 0038 JR3): its name in the record once systemd is asked for it, and the end of a job whose unit never
//! started, or whose start was cut off between its claim and its unit.

use super::record::{ErrorInfo, Record};
use super::store::{Store, record_id};
use super::timestamp::{now_iso, parse_iso};
use crate::{Error, Result};

/// How long a claimed core job may stay queued without a live unit before its start counts as cut off: longer than the start's time
/// limit (30 s, `START_UNIT_TIME_LIMIT`) and the unit's first step.
pub const START_GRACE_SECONDS: i64 = 120;

/// The error text of a start that was cut off.
const CUT_OFF: &str =
    "the job did not start (its start was cut off); nothing was changed: start it again";

/// A core job's claim: a record with details, or one whose unit is `-` (a claim cut off before its details were saved). No shell job
/// has the unit `-`: `hs_job` always names one.
fn is_core_claim(record: &Record, has_details: bool) -> bool {
    has_details || matches!(record.unit.as_deref(), None | Some("-"))
}

/// Whether the start of `record` counts as cut off at `now`, apart from its unit: a queued core claim, queued at least
/// [`START_GRACE_SECONDS`] before. A record without a readable queue time is never cut off.
pub(super) fn start_overdue(record: &Record, has_details: bool, now: i64) -> bool {
    record.state.as_deref() == Some("queued")
        && is_core_claim(record, has_details)
        && record
            .queued
            .as_deref()
            .and_then(parse_iso)
            .is_some_and(|queued| now.saturating_sub(queued) >= START_GRACE_SECONDS)
}

/// The writes of a job that ends `failed` before it ran: state, end, no waiting, the error of category `start` without exit status.
fn fail_unstarted(record: &mut Record, message: &str) {
    record.state = Some("failed".to_string());
    record.ended = Some(now_iso());
    record.waiting = None;
    record.error = Some(ErrorInfo {
        category: "start".to_string(),
        message: message.to_string(),
        ..Default::default()
    });
}

/// Ends `record` as a start that was cut off; the caller saves it.
pub(super) fn fail_cut_off(record: &mut Record) {
    fail_unstarted(record, CUT_OFF);
}

impl Store {
    /// The systemd unit that runs the job `id`: a core job is claimed before its unit has a name, which comes from the job's id.
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back.
    pub fn set_unit(&self, id: &str, unit: &str) -> Result<()> {
        self.update(id, |record| {
            record.unit = Some(unit.to_string());
            Ok(())
        })
    }

    /// The job `id` ends `failed` before it ran: its unit could not be asked for or did not start (JR20). The error has the
    /// category `start` and the text `message`; there is no exit status, as no program of the job ran. Only a queued core job (one
    /// with details) is ended: any other record, such as that of a shell job, stays as it is.
    ///
    /// # Errors
    /// `Refused` for a job that is not queued or has no details; `Failed` when the record cannot be locked, read or written back.
    pub fn end_unstarted(&self, id: &str, message: &str) -> Result<()> {
        if !self.details_path(id)?.is_file() {
            return Err(Error::refused(format!("job {id} is not a core job")));
        }
        self.update(id, |record| {
            if record.state.as_deref() != Some("queued") {
                return Err(Error::refused(format!("job {id} is not queued")));
            }
            fail_unstarted(record, message);
            Ok(())
        })?;
        self.remove_stamps_and_lock(id);
        Ok(())
    }

    /// Ends the core job `id` `failed` (category `start`) when its start was cut off: it is queued, it is a core claim (its unit is
    /// `-` or it has details), it was queued at least [`START_GRACE_SECONDS`] before `now`, and `unit_alive` is false. Returns whether
    /// it ended it.
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back.
    pub fn end_cut_off_start(&self, id: &str, unit_alive: bool, now: i64) -> Result<bool> {
        let has_details = self.details_path(id)?.is_file();
        // no lock yet, so a record that ended already leaves no lock file behind
        if unit_alive || !start_overdue(&self.load(id)?, has_details, now) {
            return Ok(false);
        }
        let ended = self.locked(id, || {
            let mut record = self.load(id)?;
            if !start_overdue(&record, has_details, now) {
                return Ok(false);
            }
            fail_cut_off(&mut record);
            self.save(&record)?;
            Ok(true)
        })?;
        if ended {
            self.remove_stamps_and_lock(id);
        }
        Ok(ended)
    }

    /// The queued core jobs claimed at least [`START_GRACE_SECONDS`] before `now`: each may be a start that was cut off, also one
    /// that no retry finds (cut off before its details were saved, or started without a request id). A record that cannot be read
    /// is left out; an unreadable directory gives none.
    pub fn overdue_core_starts(&self, now: i64) -> Vec<String> {
        let Some(mut names) = self.record_file_names() else {
            return Vec::new();
        };
        names.sort();
        names
            .iter()
            .filter_map(|name| record_id(name))
            .filter(|id| {
                let has_details = self.details_path(id).is_ok_and(|path| path.is_file());
                self.load(id)
                    .is_ok_and(|record| start_overdue(&record, has_details, now))
            })
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::test_support::{TemporaryDirectory, new_job, read_file, sample_details};

    #[test]
    fn only_a_queued_core_job_ends_unstarted() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let shell = new_job(&store, "hs-job-pool-sync-1");
        let running = new_job(&store, "-");
        store
            .save_details(&running, &sample_details(None, serde_json::json!({})))
            .unwrap();
        store.run(&running).unwrap();
        for id in [shell, running] {
            let before = read_file(&store, &id);
            assert!(store.end_unstarted(&id, "no").is_err());
            assert_eq!(read_file(&store, &id), before);
        }
    }

    #[test]
    fn a_job_gets_its_unit_and_can_end_unstarted() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "-");
        store
            .save_details(&id, &sample_details(None, serde_json::json!({})))
            .unwrap();
        store.set_unit(&id, "hs-job-x").unwrap();
        store
            .end_unstarted(&id, "the job could not be started")
            .unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.unit.as_deref(), Some("hs-job-x"));
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert!(record.ended.is_some() && record.exit.is_none());
        let error = record.error.unwrap();
        assert_eq!(error.category, "start");
        assert_eq!(error.message, "the job could not be started");
    }

    /// The time the job `id` was queued, as seconds since the epoch.
    fn queued_at(store: &Store, id: &str) -> i64 {
        parse_iso(store.load(id).unwrap().queued.as_deref().unwrap()).unwrap()
    }

    fn core_claim(store: &Store) -> String {
        let id = new_job(store, "-");
        store
            .save_details(&id, &sample_details(None, serde_json::json!({})))
            .unwrap();
        id
    }

    #[test]
    fn a_start_cut_off_long_enough_ago_ends_failed() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        for id in [core_claim(&store), new_job(&store, "-")] {
            let now = queued_at(&store, &id) + 121;
            assert!(store.end_cut_off_start(&id, false, now).unwrap());
            let record = store.load(&id).unwrap();
            assert_eq!(record.state.as_deref(), Some("failed"));
            assert!(record.ended.is_some() && record.exit.is_none());
            let error = record.error.unwrap();
            assert_eq!(error.category, "start");
            assert_eq!(error.message, CUT_OFF);
            assert!(!store.lock_path(&id).exists());
            // once ended, a second check changes nothing
            let before = read_file(&store, &id);
            assert!(!store.end_cut_off_start(&id, false, now).unwrap());
            assert_eq!(read_file(&store, &id), before);
        }
    }

    #[test]
    fn overdue_core_starts_are_the_old_queued_core_claims() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let with_details = core_claim(&store);
        let without_details = new_job(&store, "-");
        let running = core_claim(&store);
        store.run(&running).unwrap();
        new_job(&store, "hs-job-x-1200");
        let now = queued_at(&store, &with_details) + 121;
        let mut wanted = vec![with_details.clone(), without_details];
        wanted.sort();
        assert_eq!(store.overdue_core_starts(now), wanted);
        assert!(store.overdue_core_starts(now - 61).is_empty());
    }

    #[test]
    fn a_recent_live_running_or_shell_job_is_not_cut_off() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let recent = core_claim(&store);
        let alive = core_claim(&store);
        let running = core_claim(&store);
        store.run(&running).unwrap();
        let shell = new_job(&store, "hs-job-x-1200");
        for (id, unit_alive, after) in [
            (recent, false, 60),
            (alive, true, 121),
            (running, false, 121),
            (shell, false, 121),
        ] {
            let before = read_file(&store, &id);
            let now = queued_at(&store, &id) + after;
            assert!(!store.end_cut_off_start(&id, unit_alive, now).unwrap());
            assert_eq!(read_file(&store, &id), before, "{id}");
        }
    }
}
