//! `reconcile`: the records of jobs that ended without saying so, after a restart or a stopped unit.

use super::record::{ErrorInfo, Record};
use super::store::{Store, record_id};
use super::system::System;
use super::timestamp::{
    floor_seconds, format_iso, now_iso, now_whole_seconds, parse_iso, seconds_as_float,
};
use super::unit::{fail_cut_off, start_overdue};
use crate::Result;
use crate::system::UnitState;
use std::time::Duration;

/// What a reconcile run did: one line per record marked interrupted (id, slug, description) and the failures.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// The id, slug and description of each job that was marked, ready for a tab-separated line.
    pub lines: Vec<(String, String, String)>,
    /// One message for each record that could not be looked at or changed; the others were still handled.
    pub errors: Vec<String>,
}

/// A field of a tab-separated output line: no tabs or line breaks, `-` when empty.
fn one_line(text: Option<&str>) -> String {
    let mut out = String::new();
    let mut in_break = false;
    for character in text.unwrap_or("").chars() {
        if matches!(character, '\t' | '\r' | '\n') {
            if !in_break {
                out.push(' ');
                in_break = true;
            }
        } else {
            out.push(character);
            in_break = false;
        }
    }
    match out.trim() {
        "" => "-".to_string(),
        trimmed => trimmed.to_string(),
    }
}

/// When the job started, or was queued if it never started.
fn began_at(record: &Record) -> Option<i64> {
    let text = match record.started.as_deref() {
        Some(started) if !started.is_empty() => Some(started),
        _ => record.queued.as_deref(),
    };
    text.and_then(parse_iso)
}

/// Mark as interrupted: when it ended, the exit status systemd still knows, and why.
fn interrupt(record: &mut Record, ended: String, exit: Option<i64>, message: &str) {
    record.ended = Some(ended);
    record.state = Some("interrupted".to_string());
    record.waiting = None;
    record.exit = exit;
    record.error = Some(ErrorInfo {
        category: "interrupted".to_string(),
        message: message.to_string(),
        ..Default::default()
    });
}

/// The error message of a record that boot's reconcile ends.
const ENDED_BY_RESTART: &str = "the job did not finish; the server restarted or the unit stopped";
/// The error message of a record that the job monitor of `hobnixd` ends.
const ENDED_UNSAID: &str = "the job ended without saying so; its unit is no longer running";

/// When an active record counts as gone, and how it ends then.
enum GoneRule<'a> {
    /// At boot: the job began before this boot (or that cannot be told) and its unit is not alive now. It ended when the machine
    /// booted.
    Boot {
        boot: Option<f64>,
        system: &'a dyn System,
    },
    /// The job monitor saw the unit dead at two looks apart (`state` is the last one): it ended now, with the unit's exit status.
    SeenDead { state: &'a UnitState, now: i64 },
}

/// A record of a job that may still run (queued, running or waiting), as the job monitor follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveJob {
    /// The job id.
    pub id: String,
    /// The systemd unit that runs it; None while it has none (`-` or not set).
    pub unit: Option<String>,
    /// When it started, or was queued if it never started (whole seconds since the epoch); None when that cannot be read.
    pub began: Option<i64>,
}

/// A record that was ended because its job was gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The job id.
    pub id: String,
    /// The description as one line, `-` when there is none: what reconcile's line and its `job.interrupted` text show.
    pub description: String,
    /// True for a core start that was cut off (ended `failed`), false for a job ended `interrupted`.
    pub cut_off: bool,
}

/// What [`Store::end_dead`] did with a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeadEnd {
    /// The record was ended.
    Ended(Ended),
    /// The record ended, changed or names another unit in the meantime, or the unit is alive: nothing was written.
    LeftAlone,
    /// The record's lock stayed taken: nothing was written, a later look tries again.
    Locked,
}

impl Store {
    /// `reconcile`: mark queued/running records whose unit is gone as interrupted. Never re-runs anything.
    pub fn reconcile(&self, sys: &dyn System) -> Reconciled {
        let mut out = Reconciled::default();
        let Some(mut names) = self.record_file_names() else {
            return out;
        };
        // by file name, not by id: `a-b.json` sorts before `a.json`
        names.sort();
        let boot = sys.boot_time();
        let rule = GoneRule::Boot { boot, system: sys };
        for id in names.iter().filter_map(|name| record_id(name)) {
            match self.end_if_gone(id, &rule) {
                Ok(Some((record, _))) => out.lines.push((
                    id.to_string(),
                    one_line(record.slug.as_deref()),
                    one_line(record.description.as_deref()),
                )),
                Ok(None) => {}
                Err(error) => out.errors.push(error.to_string()),
            }
        }
        out
    }

    /// The records that may still run (queued, running, waiting), sorted by id; none while the directory does not exist. A record
    /// that cannot be read is skipped: the next look tries it again.
    ///
    /// # Errors
    /// `Failed` when the directory exists but cannot be read.
    pub fn active_records(&self) -> Result<Vec<ActiveJob>> {
        let Some(mut names) = self.record_file_names() else {
            if self.dir.exists() {
                return Err(crate::Error::failed("cannot read the job directory"));
            }
            return Ok(Vec::new());
        };
        names.sort();
        Ok(names
            .iter()
            .filter_map(|name| record_id(name))
            .filter_map(|id| self.load(id).ok())
            .filter(Record::is_active)
            .filter_map(|record| {
                Some(ActiveJob {
                    began: began_at(&record),
                    unit: record.unit.filter(|unit| !unit.is_empty() && unit != "-"),
                    id: record.id?,
                })
            })
            .collect())
    }

    /// The job monitor's end of a job whose unit `state` was seen dead at two looks: under the record's lock, a record that is still
    /// active and still names that unit ends `interrupted` with the unit's exit status, or `failed` when it is a core start that was
    /// cut off (as [`Store::reconcile`] ends it). It waits at most `lock_wait` for the lock, so that a look ends in time; the job's
    /// own writers keep waiting as long as it takes. The caller sends the event.
    ///
    /// # Errors
    /// `Failed` when the record cannot be read or written, or its lock file cannot be opened or locked.
    pub fn end_dead(
        &self,
        id: &str,
        state: &UnitState,
        now: i64,
        lock_wait: Duration,
    ) -> Result<DeadEnd> {
        // no lock yet, so a finished record leaves no lock file behind
        if state.is_alive() || !self.load(id)?.is_active() {
            return Ok(DeadEnd::LeftAlone);
        }
        let rule = GoneRule::SeenDead { state, now };
        let Some(ended) = self.locked_within(id, lock_wait, || self.end_locked(id, &rule))? else {
            return Ok(DeadEnd::Locked);
        };
        let Some((record, cut_off)) = ended else {
            return Ok(DeadEnd::LeftAlone);
        };
        self.remove_stamps_and_lock(id);
        Ok(DeadEnd::Ended(Ended {
            id: id.to_string(),
            description: one_line(record.description.as_deref()),
            cut_off,
        }))
    }

    /// The record as saved when its job was ended, and whether it was a cut-off start; None when it is left alone.
    fn end_if_gone(&self, id: &str, rule: &GoneRule<'_>) -> Result<Option<(Record, bool)>> {
        // no lock yet, so a finished record leaves no lock file behind
        if !self.load(id)?.is_active() {
            return Ok(None);
        }
        let ended = self.locked(id, || self.end_locked(id, rule))?;
        if ended.is_some() {
            self.remove_stamps_and_lock(id);
        }
        Ok(ended)
    }

    /// See [`Store::end_if_gone`]. The caller holds the lock.
    fn end_locked(&self, id: &str, rule: &GoneRule<'_>) -> Result<Option<(Record, bool)>> {
        let mut record = self.load(id)?;
        if !record.is_active() {
            return Ok(None);
        }
        let unit = record.unit.as_deref().filter(|name| *name != "-");
        let unit_alive = |named: Option<&str>| match rule {
            GoneRule::Boot { system, .. } => named.is_some_and(|name| system.unit_alive(name)),
            // seen dead at two looks; a record that names another unit now is left alone just below
            GoneRule::SeenDead { .. } => false,
        };
        if let GoneRule::SeenDead { state, .. } = rule
            && unit != Some(state.name.as_str())
        {
            return Ok(None);
        }
        let checked_at = match rule {
            GoneRule::Boot { .. } => now_whole_seconds(),
            GoneRule::SeenDead { now, .. } => *now,
        };
        // a core claim whose start was cut off between its claim and its unit ends failed, also after this boot (step 8)
        let has_details = self.details_path(id)?.is_file();
        if start_overdue(&record, has_details, checked_at) && !unit_alive(unit) {
            fail_cut_off(&mut record);
            self.save(&record)?;
            return Ok(Some((record, true)));
        }
        match rule {
            GoneRule::Boot { boot, system } => {
                let began = began_at(&record);
                if let (Some(boot), Some(began)) = (boot, began)
                    && seconds_as_float(began) >= *boot
                {
                    // started after this boot (a job may be between its record and its unit): not a restart victim
                    return Ok(None);
                }
                if system.unit_alive(unit.unwrap_or("")) {
                    return Ok(None);
                }
                let ended = boot
                    .filter(|_| began.is_some())
                    .map_or_else(now_iso, |boot| format_iso(floor_seconds(boot)));
                interrupt(&mut record, ended, None, ENDED_BY_RESTART);
            }
            GoneRule::SeenDead { state, now } => {
                let exit = state.main_status.map(i64::from);
                interrupt(&mut record, format_iso(*now), exit, ENDED_UNSAID);
            }
        }
        self.save(&record)?;
        Ok(Some((record, false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::START_GRACE_SECONDS;
    use crate::jobs::test_support::{FakeSystem, TemporaryDirectory, new_job, sample_details};
    use crate::jobs::timestamp::now_epoch_seconds;
    use std::fs;

    #[test]
    fn reconcile_marks_only_the_gone_ones() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let gone = new_job(&store, "hs-job-gone");
        let alive = new_job(&store, "hs-job-alive");
        let done = new_job(&store, "hs-job-done");
        let fresh = new_job(&store, "hs-job-fresh");
        store.finish(&done, 0).unwrap();
        for id in [&gone, &alive] {
            let mut record = store.load(id).unwrap();
            record.started = Some("2024-01-01T00:00:00Z".into());
            record.description = Some("line\none\ttwo".into());
            store.save(&record).unwrap();
        }
        let boot = seconds_as_float(parse_iso("2024-06-01T00:00:30Z").unwrap());
        // `fresh` was queued now, after the fake boot
        let reconciled = store.reconcile(&FakeSystem {
            alive: vec!["hs-job-alive"],
            boot: Some(boot),
        });
        assert!(reconciled.errors.is_empty());
        assert_eq!(reconciled.lines.len(), 1, "{:?}", reconciled.lines);
        let line = reconciled.lines.iter().find(|line| line.0 == gone).unwrap();
        assert_eq!(line.1, "pool-sync");
        assert_eq!(line.2, "line one two");
        let record = store.load(&gone).unwrap();
        assert_eq!(record.state.as_deref(), Some("interrupted"));
        assert_eq!(record.ended.as_deref(), Some("2024-06-01T00:00:30Z"));
        assert_eq!(record.exit, None);
        assert_eq!(record.error.unwrap().category, "interrupted");
        assert!(!store.lock_path(&gone).exists());
        // the alive one and the one queued after boot stay as they are
        let state = |id: &str| store.load(id).unwrap().state.unwrap();
        assert_eq!(state(&alive), "queued");
        assert_eq!(state(&fresh), "queued");
        assert_eq!(state(&done), "ok");
    }

    #[test]
    fn reconcile_spares_jobs_that_began_after_boot_and_reports_bad_records() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-new");
        let system = FakeSystem {
            alive: vec![],
            boot: Some(now_epoch_seconds() - 100.0),
        };
        fs::write(store.dir.join("garbage.json"), "{}").unwrap();
        let reconciled = store.reconcile(&system);
        assert!(reconciled.lines.is_empty());
        assert_eq!(reconciled.errors, vec!["bad job id".to_string()]);
        assert_eq!(store.load(&id).unwrap().state.as_deref(), Some("queued"));
        // without a boot time the unit decides
        let without_boot_time = FakeSystem {
            alive: vec![],
            boot: None,
        };
        assert_eq!(store.reconcile(&without_boot_time).lines.len(), 1);
        assert_eq!(
            store.load(&id).unwrap().state.as_deref(),
            Some("interrupted")
        );
    }

    #[test]
    fn reconcile_ends_a_cut_off_core_start_failed_and_spares_a_shell_job() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let core = new_job(&store, "-");
        store
            .save_details(&core, &sample_details(None, serde_json::json!({})))
            .unwrap();
        let shell = new_job(&store, "hs-job-shell");
        let five_minutes_ago = format_iso(now_whole_seconds() - 300);
        for id in [&core, &shell] {
            let mut record = store.load(id).unwrap();
            record.queued = Some(five_minutes_ago.clone());
            store.save(&record).unwrap();
        }
        let system = FakeSystem {
            alive: vec![],
            boot: Some(now_epoch_seconds() - 3600.0),
        };
        let reconciled = store.reconcile(&system);
        assert!(reconciled.errors.is_empty());
        let marked: Vec<&str> = reconciled
            .lines
            .iter()
            .map(|line| line.0.as_str())
            .collect();
        assert_eq!(marked, [core.as_str()]);
        let record = store.load(&core).unwrap();
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert_eq!(record.error.unwrap().category, "start");
        assert!(!store.lock_path(&core).exists());
        assert_eq!(store.load(&shell).unwrap().state.as_deref(), Some("queued"));
    }

    #[test]
    fn reconcile_without_a_directory_is_empty() {
        let temporary = TemporaryDirectory::new();
        let reconciled = temporary.store().reconcile(&FakeSystem {
            alive: vec![],
            boot: None,
        });
        assert_eq!(reconciled, Reconciled::default());
    }

    /// How long the tests let `end_dead` wait for a lock.
    const WAIT: Duration = Duration::from_millis(100);

    fn dead(unit: &str, status: Option<i32>) -> UnitState {
        UnitState {
            name: unit.to_string(),
            active: crate::system::ActiveState::Failed,
            result: Some("exit-code".to_string()),
            main_status: status,
        }
    }

    #[test]
    fn the_active_records_name_their_unit_and_when_they_began() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        assert_eq!(store.active_records().unwrap(), []);
        let running = new_job(&store, "hs-job-a");
        let claim = new_job(&store, "-");
        let done = new_job(&store, "hs-job-done");
        store.finish(&done, 0).unwrap();
        let active = store.active_records().unwrap();
        let ids: Vec<&str> = active.iter().map(|job| job.id.as_str()).collect();
        let mut want = vec![running.as_str(), claim.as_str()];
        want.sort_unstable();
        assert_eq!(ids, want);
        let unit = |id: &str| active.iter().find(|job| job.id == id).unwrap().unit.clone();
        assert_eq!(unit(&running).as_deref(), Some("hs-job-a"));
        assert_eq!(unit(&claim), None);
        assert!(active.iter().all(|job| job.began.is_some()));
    }

    #[test]
    fn a_dead_unit_ends_its_job_interrupted_with_its_exit_status() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-dead");
        store.run(&id).unwrap();
        let now = now_whole_seconds();
        let ended = store
            .end_dead(&id, &dead("hs-job-dead", Some(137)), now, WAIT)
            .unwrap();
        assert_eq!(
            ended,
            DeadEnd::Ended(Ended {
                id: id.clone(),
                description: "hs pool sync".to_string(),
                cut_off: false,
            })
        );
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("interrupted"));
        assert_eq!(record.exit, Some(137));
        assert_eq!(record.ended, Some(format_iso(now)));
        assert_eq!(record.error.unwrap().message, ENDED_UNSAID);
        assert!(!store.lock_path(&id).exists());
        // ended already: left alone
        assert_eq!(
            store
                .end_dead(&id, &dead("hs-job-dead", None), now, WAIT)
                .unwrap(),
            DeadEnd::LeftAlone
        );
    }

    #[test]
    fn a_record_whose_lock_stays_taken_is_tried_again_later() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-dead");
        let now = now_whole_seconds();
        let holder = fs::File::create(store.lock_path(&id)).unwrap();
        holder.lock().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(
            store
                .end_dead(&id, &dead("hs-job-dead", None), now, WAIT)
                .unwrap(),
            DeadEnd::Locked
        );
        // it waited, but not for ever
        let waited = started.elapsed();
        assert!(WAIT <= waited && waited < WAIT * 20, "{waited:?}");
        assert_eq!(store.load(&id).unwrap().state.as_deref(), Some("queued"));
        drop(holder);
        let ended = store
            .end_dead(&id, &dead("hs-job-dead", None), now, WAIT)
            .unwrap();
        assert!(matches!(ended, DeadEnd::Ended(_)), "{ended:?}");
    }

    #[test]
    fn an_alive_unit_another_unit_or_an_ended_record_is_left_alone() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-live");
        let now = now_whole_seconds();
        let mut alive = dead("hs-job-live", None);
        alive.active = crate::system::ActiveState::Deactivating;
        assert_eq!(
            store.end_dead(&id, &alive, now, WAIT).unwrap(),
            DeadEnd::LeftAlone
        );
        assert_eq!(
            store
                .end_dead(&id, &dead("hs-job-other", None), now, WAIT)
                .unwrap(),
            DeadEnd::LeftAlone
        );
        store.finish(&id, 0).unwrap();
        assert_eq!(
            store
                .end_dead(&id, &dead("hs-job-live", None), now, WAIT)
                .unwrap(),
            DeadEnd::LeftAlone
        );
        assert_eq!(store.load(&id).unwrap().state.as_deref(), Some("ok"));
    }

    #[test]
    fn a_dead_core_start_cut_off_ends_failed() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let core = new_job(&store, "-");
        store
            .save_details(&core, &sample_details(None, serde_json::json!({})))
            .unwrap();
        let unit = format!("hs-job-{core}");
        store.set_unit(&core, &unit).unwrap();
        let now = now_whole_seconds() + START_GRACE_SECONDS;
        let ended = store
            .end_dead(&core, &dead(&unit, None), now, WAIT)
            .unwrap();
        assert!(matches!(ended, DeadEnd::Ended(Ended { cut_off: true, .. })));
        let record = store.load(&core).unwrap();
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert_eq!(record.exit, None);
    }

    #[test]
    fn one_line_collapses() {
        assert_eq!(one_line(None), "-");
        assert_eq!(one_line(Some(" \n\t ")), "-");
        assert_eq!(one_line(Some("a\r\n\tb ")), "a b");
    }
}
