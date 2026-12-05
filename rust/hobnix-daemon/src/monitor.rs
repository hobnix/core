//! The job monitor (ADR 0041, hobnix/core#1341): follows the systemd units of the active job records and ends the record of a job
//! whose unit died without saying so, as `hs-job-reconcile` does at boot. It never starts, stops or repeats a job, and never ends a
//! record whose unit is alive or whose state systemd does not give.
//!
//! One look: the active records (queued, running, waiting) older than the start grace, one `systemctl show` for all their units. A
//! unit that is not alive at two looks at least [`Timing::second_look`] apart has its record ended under the record lock
//! (`Store::end_dead`), then the `job.*` event goes out (ADR 0040: after the record write) and the change counter of the job list is
//! counted up. Looks come every [`Timing::tick`], after a poke, and once more when a unit was first seen dead. Nothing is kept between
//! two runs of the daemon: a job that died while it was stopped is found again by its first looks.

use crate::journal::Journal;
use hobnix_core::jobs::{ActiveJob, DeadEnd, Ended, START_GRACE_SECONDS, Store, now_whole_seconds};
use hobnix_core::log::Level;
use hobnix_core::runner::{JobEvent, JobEvents, LogEvents};
use hobnix_core::system::socket::PokeWord;
use hobnix_core::system::{Host, UnitState};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};

/// How the looks are spaced and how long one may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Between two regular looks: a lost poke is caught here.
    pub tick: Duration,
    /// The least time between the two looks that must both see a unit dead.
    pub second_look: Duration,
    /// The least time between the end of one look and the start of the next: a burst of pokes gives at most one more look.
    pub least_gap: Duration,
    /// How long a look waits for the lock of one record it ends; a record still locked then is tried at a later look.
    pub lock_wait: Duration,
    /// For how long after its begin a look still starts to end a record; a record due later keeps its sighting for the next look.
    pub ends_until: Duration,
}

impl Timing {
    /// 30 s between looks, 10 s between the two that end a job (ADR 0041), 2 s at least between two looks, 2 s for a record lock,
    /// ends during the first 30 s of a look.
    pub const STANDARD: Timing = Timing {
        tick: Duration::from_secs(30),
        second_look: Duration::from_secs(10),
        least_gap: Duration::from_secs(2),
        lock_wait: Duration::from_secs(2),
        ends_until: Duration::from_secs(30),
    };
}

/// The most records a look follows: one `systemctl show` (at most 200 units per call, 20 s time limit). Records are sorted by id,
/// which begins with the time: the newest wait until older ones have ended.
pub const FOLLOWED_PER_LOOK: usize = 200;

/// The longest a look with [`Timing::STANDARD`] takes. Reading the record files and one `systemctl show` (20 s); ends start only in
/// the first 30 s of the look ([`Timing::ends_until`]), and the last one started takes the record lock (2 s, [`Timing::lock_wait`]),
/// the event (`emit_event`, 60 s time limit) and the change counter (`bump_job_records`, 10 s): 30 + 2 + 60 + 10 = 102 s, and 18 s
/// for the local record files. The watchdog's age limit is built on it (`watchdog.rs`).
pub const LOOK_BUDGET: Duration = Duration::from_mins(2);

/// A unit seen dead once: which, and when; `backoff`: the next look this record brings, set once its lock was found taken.
#[derive(Debug, Clone)]
struct Sighting {
    unit: String,
    at: Instant,
    backoff: Option<Instant>,
}

/// What one look did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The records it ended.
    pub ended: Vec<Ended>,
    /// The units seen dead for the first time, waiting for the second look.
    pub first_sightings: usize,
    /// The records due to end whose lock stayed taken: a later look tries again.
    pub locked: usize,
    /// The look could not be made (no records, or no answer of systemd): nothing was ended.
    pub failed: bool,
}

/// The monitor: the store, the machine, and the units seen dead once.
#[derive(Debug)]
pub struct Monitor {
    store: Arc<Store>,
    host: Arc<Host>,
    journal: Journal,
    timing: Timing,
    seen_dead: HashMap<String, Sighting>,
}

impl Monitor {
    /// A monitor that has seen nothing yet.
    pub fn new(store: Arc<Store>, host: Arc<Host>, journal: Journal, timing: Timing) -> Monitor {
        Monitor {
            store,
            host,
            journal,
            timing,
            seen_dead: HashMap::new(),
        }
    }

    /// One look at `now` (`wall` is the same time in seconds since the epoch, for the records). Blocking: it reads files and asks
    /// systemd.
    pub fn look(&mut self, wall: i64, now: Instant) -> Look {
        // the real clock, not `now`: what bounds the time the look takes
        let begun = Instant::now();
        let mut look = Look::default();
        let active = match self.store.active_records() {
            Ok(active) => active,
            Err(error) => {
                self.warn("job_records_unreadable", &error.to_string());
                look.failed = true;
                return look;
            }
        };
        let followed: Vec<(String, String)> = active
            .into_iter()
            .filter(|job| old_enough(job, wall))
            .filter_map(|job| Some((job.id, job.unit?)))
            .take(FOLLOWED_PER_LOOK)
            .collect();
        self.seen_dead
            .retain(|id, _| followed.iter().any(|(job, _)| job == id));
        if followed.is_empty() {
            return look;
        }
        let units: Vec<&str> = followed.iter().map(|(_, unit)| unit.as_str()).collect();
        let states = match self.host.systemd().unit_states(&units) {
            Ok(states) => states,
            Err(error) => {
                // unknown counts as alive: nothing is ended, and the sightings wait for an answer
                self.warn("systemd_unanswered", &error.to_string());
                look.failed = true;
                return look;
            }
        };
        for (id, unit) in &followed {
            // a unit systemd gave no block for is unknown, which counts as alive
            match states.iter().find(|state| &state.name == unit) {
                Some(state) if !state.is_alive() => {
                    let may_end = begun.elapsed() < self.timing.ends_until;
                    self.dead(id, state, (wall, now), may_end, &mut look);
                }
                Some(_) | None => {
                    self.seen_dead.remove(id);
                }
            }
        }
        look
    }

    /// A unit seen dead at this look (`at`: the time as the records and as the monotonic clock have it): the first sighting is
    /// noted, the second one at least [`Timing::second_look`] later ends the record, while the look `may_end` still. A record
    /// that is not ended now (late in the look, or its lock taken) keeps its sighting, and a later look ends it. A taken lock
    /// backs off: the record brings no look before the next tick, so a lock held for long does not bring a look every few seconds.
    fn dead(
        &mut self,
        id: &str,
        state: &UnitState,
        at: (i64, Instant),
        may_end: bool,
        look: &mut Look,
    ) {
        let (wall, now) = at;
        let second_look_due = self
            .seen_dead
            .get(id)
            .filter(|seen| seen.unit == state.name)
            .map(|seen| now.duration_since(seen.at) >= self.timing.second_look);
        match second_look_due {
            Some(true) if may_end => {
                match self.store.end_dead(id, state, wall, self.timing.lock_wait) {
                    Ok(DeadEnd::Ended(ended)) => {
                        self.seen_dead.remove(id);
                        self.announce(&ended);
                        look.ended.push(ended);
                    }
                    Ok(DeadEnd::LeftAlone) => {
                        self.seen_dead.remove(id);
                    }
                    Ok(DeadEnd::Locked) => {
                        look.locked += 1;
                        if let Some(seen) = self.seen_dead.get_mut(id) {
                            seen.backoff = Some(now + self.timing.tick);
                        }
                    }
                    Err(error) => {
                        self.seen_dead.remove(id);
                        self.warn("job_record_unwritten", &error.to_string());
                    }
                }
            }
            Some(_) => {}
            None => {
                let sighting = Sighting {
                    unit: state.name.clone(),
                    at: now,
                    backoff: None,
                };
                self.seen_dead.insert(id.to_string(), sighting);
                look.first_sightings += 1;
            }
        }
    }

    /// When the next look must come at the latest: the tick, or sooner for a unit seen dead once whose lock was not found taken.
    pub fn next_look(&self, now: Instant) -> Instant {
        self.seen_dead
            .values()
            .map(|seen| seen.backoff.unwrap_or(seen.at + self.timing.second_look))
            .fold(now + self.timing.tick, Instant::min)
    }

    /// The event of an ended record, then the change counter of the job list; each best effort.
    fn announce(&self, ended: &Ended) {
        let event = event_of(ended);
        let state = if ended.cut_off {
            "failed"
        } else {
            "interrupted"
        };
        self.journal.write(
            Level::Info,
            "job_ended",
            &[("job", &ended.id), ("state", state)],
        );
        if let Err(error) = (LogEvents { host: &self.host }).send(&event) {
            self.warn("job_event_unsent", &error.to_string());
        }
        if self.host.scripts().bump_job_records().is_err() {
            // best effort, as every writer of a record: the web interface reads the list again at its next look
        }
    }

    fn warn(&self, event: &str, error: &str) {
        self.journal.write(Level::Warn, event, &[("error", error)]);
    }
}

/// Whether a record has had its start grace: the shell writes the record before it starts the unit.
fn old_enough(job: &ActiveJob, wall: i64) -> bool {
    job.began
        .is_some_and(|began| wall.saturating_sub(began) >= START_GRACE_SECONDS)
}

/// The `job.*` event of an ended record, as lib/job.sh's `reconcile` sends it: `job.failed` without an exit status for a cut-off
/// start, `job.interrupted` with the description for the others.
pub fn event_of(ended: &Ended) -> JobEvent {
    if ended.cut_off {
        JobEvent::unstarted(&ended.id, None)
    } else {
        JobEvent::interrupted(&ended.id, &ended.description)
    }
}

/// Runs the monitor until the shutdown token turns true: a look at once, then at each tick, after each poke `jobs`, and when a unit
/// seen dead once is due for its second look, never sooner than [`Timing::least_gap`] after the last look. Pokes are combined: the
/// pokes waiting when a look starts are all answered by it, so a burst gives at most one more look. The looks run on the blocking
/// pool. `progress` gets the time of each look that completed: systemd's watchdog is fed only while it is recent (`watchdog.rs`).
pub async fn run(
    mut monitor: Monitor,
    mut pokes: mpsc::Receiver<PokeWord>,
    mut shutdown: watch::Receiver<bool>,
    progress: watch::Sender<Instant>,
) {
    let least_gap = monitor.timing.least_gap;
    let mut due = Instant::now();
    let mut earliest = due;
    // a poke `jobs` came since the last look
    let mut waiting_poke = false;
    loop {
        let start = if waiting_poke {
            earliest
        } else {
            due.max(earliest)
        };
        tokio::select! {
            // cancel safe: `changed` and `recv` lose nothing when another branch wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
                continue;
            }
            poke = pokes.recv(), if !waiting_poke && !pokes.is_closed() => {
                waiting_poke = poke == Some(PokeWord::Jobs);
                continue;
            }
            () = sleep_until(start) => {}
        }
        // this look answers every poke so far
        waiting_poke = false;
        while pokes.try_recv().is_ok() {}
        let looked = tokio::task::spawn_blocking(move || {
            let now = Instant::now();
            monitor.look(now_whole_seconds(), now);
            monitor
        })
        .await;
        let Ok(next) = looked else {
            // a look that panicked ends the task, and the supervisor ends the daemon so that systemd starts it again
            return;
        };
        monitor = next;
        let looked_at = Instant::now();
        progress.send_replace(looked_at);
        due = monitor.next_look(looked_at);
        earliest = looked_at + least_gap;
    }
}

#[cfg(test)]
mod tests;
