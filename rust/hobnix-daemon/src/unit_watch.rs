//! The unit watcher (ADR 0041 rule 16, hobnix/core#1341 step 3; it replaces `hs-unit-watch`, scripts/unit-watch.py): follows the
//! changed properties of the units on the system bus (`Systemd::follow_units`, `busctl monitor`) and counts up the live-state topics
//! that scripts/lib/unit-topics.tsv names for a unit whose `ActiveState` changed, so that a page shows a stop or a crash without
//! waiting for the collector, which stays the safety net. Changes within [`COALESCE`] are one call of `live.sh refresh`. A change of
//! a job unit (`hs-job-*`) also wakes the job monitor. It never changes a unit.
//!
//! When `busctl` ends or cannot start, the watcher starts it again after [`RESTART_DELAY`], twice as long after each run that gave
//! no line, up to [`RESTART_DELAY_MAX`] (ADR 0036 SA7: reconnecting is the daemon's job).

mod marks;

pub use self::marks::{Rules, Seen, Watcher, parse};
use crate::journal::Journal;
use hobnix_core::log::Level;
use hobnix_core::system::socket::PokeWord;
use hobnix_core::system::{Followed, Host, LineFollower};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

/// Changes within this time are one refresh, as `HS_UNIT_COALESCE` was by default.
pub const COALESCE: Duration = Duration::from_secs(1);
/// How long one wait for a line lasts at most, so that a stop is seen within it.
const RECEIVE_WAIT: Duration = Duration::from_secs(1);
/// The wait before `busctl` is started again, as `RestartSec` of `hs-unit-watch` was.
pub const RESTART_DELAY: Duration = Duration::from_secs(5);
/// The longest wait before a new start, after runs that gave no line.
pub const RESTART_DELAY_MAX: Duration = Duration::from_mins(5);

/// The prefix of the units of jobs, whose changes wake the job monitor.
const JOB_UNIT_PREFIX: &str = "hs-job-";

/// How one run of the follower ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowEnd {
    /// The program ended; `any_line`: it gave at least one line.
    Ended {
        /// Whether a line came before the end.
        any_line: bool,
    },
    /// The daemon stops.
    Stopped,
}

/// The watcher: the machine, the topics seen, and the monitor's queue of pokes.
#[derive(Debug)]
pub struct UnitWatch {
    host: Arc<Host>,
    watcher: Watcher,
    jobs: mpsc::Sender<PokeWord>,
    journal: Journal,
    coalesce: Duration,
}

impl UnitWatch {
    /// A watcher with `rules` that counts up through `host` and pokes the job monitor through `jobs`.
    pub fn new(
        host: Arc<Host>,
        rules: Rules,
        jobs: mpsc::Sender<PokeWord>,
        journal: Journal,
        coalesce: Duration,
    ) -> UnitWatch {
        UnitWatch {
            host,
            watcher: Watcher::new(rules),
            jobs,
            journal,
            coalesce,
        }
    }

    /// Reads `follower` until it ends or `stop` turns true. Blocking. The topics still waiting at the end are counted up; at a stop
    /// they are not (the collector reads them anyway).
    pub fn follow(
        &mut self,
        follower: &mut dyn LineFollower,
        stop: &watch::Receiver<bool>,
    ) -> FollowEnd {
        let mut pending = BTreeSet::new();
        let mut since: Option<Instant> = None;
        let mut any_line = false;
        loop {
            if *stop.borrow() {
                return FollowEnd::Stopped;
            }
            let wait = since.map_or(RECEIVE_WAIT, |since| {
                (since + self.coalesce)
                    .saturating_duration_since(Instant::now())
                    .min(RECEIVE_WAIT)
            });
            match follower.next_line(wait) {
                Followed::Line(line) => {
                    any_line = true;
                    let topics = self.take(&line);
                    if !topics.is_empty() {
                        since.get_or_insert_with(Instant::now);
                        pending.extend(topics);
                    }
                }
                Followed::Nothing => {}
                Followed::Ended => {
                    self.refresh(&mut pending);
                    return FollowEnd::Ended { any_line };
                }
            }
            if since.is_some_and(|since| since.elapsed() >= self.coalesce) {
                self.refresh(&mut pending);
                since = None;
            }
        }
    }

    /// The topics one line marks; a changed job unit pokes the job monitor at once.
    fn take(&mut self, line: &str) -> BTreeSet<String> {
        let Some((unit, seen)) = parse(line) else {
            return BTreeSet::new();
        };
        let Some(topics) = self.watcher.topics_for(&unit, &seen) else {
            return BTreeSet::new();
        };
        if unit.starts_with(JOB_UNIT_PREFIX) {
            // full: a look is pending anyway; closed: the daemon stops
            self.jobs.try_send(PokeWord::Jobs).unwrap_or_default();
        }
        topics
    }

    /// Counts up the waiting topics, best effort: a failure is one journal line, and the collector reads them at its interval.
    fn refresh(&self, pending: &mut BTreeSet<String>) {
        if pending.is_empty() {
            return;
        }
        let topics: Vec<String> = std::mem::take(pending).into_iter().collect();
        if let Err(error) = self.host.scripts().refresh_topics(&topics) {
            self.warn("unit_topics_unrefreshed", &error.to_string());
        }
    }

    /// Follows the units until `stop` turns true, starting `busctl` again after each end. Blocking.
    pub fn watch(&mut self, stop: &watch::Receiver<bool>) {
        let mut delay = RESTART_DELAY;
        while !*stop.borrow() {
            let any_line = match self.host.systemd().follow_units() {
                Ok(mut follower) => match self.follow(follower.as_mut(), stop) {
                    FollowEnd::Stopped => return,
                    FollowEnd::Ended { any_line } => {
                        self.warn("unit_follower_ended", "busctl monitor ended");
                        any_line
                    }
                },
                Err(error) => {
                    self.warn("unit_follower_unstarted", &error.to_string());
                    false
                }
            };
            delay = if any_line {
                RESTART_DELAY
            } else {
                delay.saturating_mul(2).min(RESTART_DELAY_MAX)
            };
            wait_unless_stopped(delay, stop);
        }
    }

    fn warn(&self, event: &str, error: &str) {
        self.journal.write(Level::Warn, event, &[("error", error)]);
    }
}

/// Sleeps `delay` in steps of [`RECEIVE_WAIT`], ending early at a stop.
fn wait_unless_stopped(delay: Duration, stop: &watch::Receiver<bool>) {
    let until = Instant::now() + delay;
    while !*stop.borrow() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(RECEIVE_WAIT));
    }
}

/// Runs the watcher until the shutdown token turns true: reads the rules from `rules_file`, then follows the units on the blocking
/// pool. Without rules one warning says so and the task waits for the stop: the job monitor runs on, and the collector stays the
/// safety net of the pages.
pub async fn run(
    host: Arc<Host>,
    rules_file: Option<PathBuf>,
    jobs: mpsc::Sender<PokeWord>,
    mut shutdown: watch::Receiver<bool>,
    journal: Journal,
) {
    let stop = shutdown.clone();
    let read = tokio::task::spawn_blocking(move || {
        let path = rules_file.ok_or_else(|| "HS_SCRIPTS is not set".to_string())?;
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
    })
    .await;
    let rules = match read {
        Ok(Ok(text)) => Rules::parse(&text),
        Ok(Err(error)) => {
            journal.write(Level::Warn, "unit_topics_unread", &[("error", &error)]);
            // an error here is a dropped sender: the daemon stops anyway
            let _stopped = shutdown.wait_for(|stopping| *stopping).await.is_ok();
            return;
        }
        Err(_) => return,
    };
    let mut watcher = UnitWatch::new(host, rules, jobs, journal, COALESCE);
    // the loop ends at the stop; the supervisor waits for it with its deadline
    tokio::task::spawn_blocking(move || watcher.watch(&stop))
        .await
        .unwrap_or_default();
}

#[cfg(test)]
mod tests;
