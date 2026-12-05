//! The owner of every long-lived task of the daemon (docs/CODE-PRACTICES.md "Rust: async and daemon"). It keeps each `JoinHandle`,
//! ends the daemon on a stop signal, and also when a task ends early or panics, so that systemd restarts it (`Restart=on-failure`).
//! A stop sets the shutdown token, then waits for the tasks with a deadline. Jobs are systemd units of their own and are never touched.

use crate::journal::Journal;
use hobnix_core::log::Level;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::sync::watch;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::{Instant, timeout_at};

/// How long the tasks have to end after a stop (the unit gives the daemon 20 s, `TimeoutStopSec`).
pub const SHUTDOWN_DEADLINE: Duration = Duration::from_secs(10);

/// What ended the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A stop signal came, and every task ended within the deadline.
    Stopped,
    /// A task ended by itself (or was cancelled) before the daemon was stopped.
    TaskEnded(&'static str),
    /// A task panicked.
    TaskPanicked(&'static str),
    /// After a stop signal these tasks did not end within the deadline; they were aborted.
    DeadlineMissed(Vec<&'static str>),
    /// The stop signals could not be set up, so the daemon did not start its tasks.
    NoSignals,
}

impl Outcome {
    /// The exit code of the daemon: 0 after a requested stop, 1 for anything else (systemd restarts the unit then). A stop whose
    /// tasks missed the deadline still exits 0: the stop was asked for (a reboot or a switch), the journal has the late tasks, and a
    /// failed unit would push a failure alert for it.
    pub fn exit_code(&self) -> u8 {
        match self {
            Outcome::Stopped | Outcome::DeadlineMissed(_) => 0,
            Outcome::TaskEnded(_) | Outcome::TaskPanicked(_) | Outcome::NoSignals => 1,
        }
    }
}

/// SIGTERM (systemd's stop) and SIGINT, set up before the tasks start, so that no stop is lost.
#[derive(Debug)]
pub struct StopSignals {
    terminate: Signal,
    interrupt: Signal,
}

impl StopSignals {
    /// Sets up the handlers. Runs inside the runtime.
    ///
    /// # Errors
    /// When the runtime cannot set up a signal handler.
    pub fn new() -> io::Result<StopSignals> {
        Ok(StopSignals {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    /// Waits for the first stop signal and returns its name.
    pub async fn recv(mut self) -> &'static str {
        // both branches are cancel safe (tokio's `Signal::recv`); a stream that ends counts as its signal
        tokio::select! {
            _ = self.terminate.recv() => "SIGTERM",
            _ = self.interrupt.recv() => "SIGINT",
        }
    }
}

#[derive(Debug)]
struct Task {
    name: &'static str,
    handle: JoinHandle<()>,
}

/// What came first while the daemon ran.
enum First {
    Stop(&'static str),
    Task(usize, Result<(), JoinError>),
}

/// The owner of the tasks and of the shutdown token.
#[derive(Debug)]
pub struct Supervisor {
    journal: Journal,
    deadline: Duration,
    shutdown: watch::Sender<bool>,
    tasks: Vec<Task>,
}

impl Supervisor {
    /// A supervisor without tasks; after a stop the tasks have `deadline` to end.
    pub fn new(journal: Journal, deadline: Duration) -> Supervisor {
        Supervisor {
            journal,
            deadline,
            shutdown: watch::Sender::new(false),
            tasks: Vec::new(),
        }
    }

    /// The shutdown token: it turns true when the daemon stops. A task watches it and ends.
    pub fn shutdown_token(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    /// Starts `task` under `name`. It runs until the daemon stops; ending earlier ends the daemon.
    pub fn spawn(&mut self, name: &'static str, task: impl Future<Output = ()> + Send + 'static) {
        let handle = tokio::spawn(task);
        self.tasks.push(Task { name, handle });
    }

    /// Runs until `stop` is ready or a task ends, then sets the shutdown token and waits for the other tasks.
    pub async fn run(mut self, stop: impl Future<Output = &'static str>) -> Outcome {
        let first = tokio::select! {
            // cancel safe: `stop` is dropped only when a task ended, and the daemon stops then anyway
            signal = stop => First::Stop(signal),
            // cancel safe: a handle that is not ready keeps its result
            (index, result) = first_end(&mut self.tasks) => First::Task(index, result),
        };
        let outcome = match first {
            First::Stop(signal) => {
                self.journal
                    .write(Level::Info, "stop", &[("signal", signal)]);
                Outcome::Stopped
            }
            First::Task(index, result) => self.ended_early(index, &result),
        };
        self.shutdown.send_replace(true);
        let late = self.join_all().await;
        match outcome {
            Outcome::Stopped if !late.is_empty() => Outcome::DeadlineMissed(late),
            Outcome::Stopped
            | Outcome::TaskEnded(_)
            | Outcome::TaskPanicked(_)
            | Outcome::DeadlineMissed(_)
            | Outcome::NoSignals => outcome,
        }
    }

    fn ended_early(&mut self, index: usize, result: &Result<(), JoinError>) -> Outcome {
        let task = self.tasks.swap_remove(index);
        let panicked = result.as_ref().is_err_and(JoinError::is_panic);
        let how = match result {
            Ok(()) => "returned",
            Err(_) if panicked => "panicked",
            Err(_) => "cancelled",
        };
        self.journal.write(
            Level::Error,
            "task_ended",
            &[("task", task.name), ("how", how)],
        );
        if panicked {
            Outcome::TaskPanicked(task.name)
        } else {
            Outcome::TaskEnded(task.name)
        }
    }

    /// Waits for the tasks until the deadline, aborts the rest and returns their names.
    async fn join_all(&mut self) -> Vec<&'static str> {
        let deadline = Instant::now() + self.deadline;
        while !self.tasks.is_empty() {
            let Ok((index, result)) = timeout_at(deadline, first_end(&mut self.tasks)).await else {
                break;
            };
            let task = self.tasks.swap_remove(index);
            if result.is_err_and(|error| error.is_panic()) {
                self.journal.write(
                    Level::Error,
                    "task_ended",
                    &[("task", task.name), ("how", "panicked")],
                );
            }
        }
        let late: Vec<&'static str> = self.tasks.iter().map(|task| task.name).collect();
        for task in self.tasks.drain(..) {
            task.handle.abort();
        }
        if !late.is_empty() {
            let names = late.join(",");
            self.journal
                .write(Level::Warn, "stop_deadline_missed", &[("tasks", &names)]);
        }
        late
    }
}

/// The first task that ends: its index and its result. Never ready without tasks.
async fn first_end(tasks: &mut [Task]) -> (usize, Result<(), JoinError>) {
    poll_fn(|context| {
        for (index, task) in tasks.iter_mut().enumerate() {
            if let Poll::Ready(result) = Pin::new(&mut task.handle).poll(context) {
                return Poll::Ready((index, result));
            }
        }
        Poll::Pending
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;

    const SHORT: Duration = Duration::from_millis(200);

    fn supervisor() -> Supervisor {
        Supervisor::new(Journal::new(Level::Error), SHORT)
    }

    /// A task that runs until the shutdown token turns true.
    fn obeying(supervisor: &Supervisor) -> impl Future<Output = ()> + Send + 'static {
        let mut token = supervisor.shutdown_token();
        async move {
            token.wait_for(|stop| *stop).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_stop_signal_ends_the_daemon_cleanly() {
        let mut supervisor = supervisor();
        let task = obeying(&supervisor);
        supervisor.spawn("obeying", task);
        let outcome = supervisor.run(async { "SIGTERM" }).await;
        assert_eq!(outcome, Outcome::Stopped);
        assert_eq!(outcome.exit_code(), 0);
    }

    #[tokio::test]
    async fn without_tasks_the_daemon_waits_for_the_stop() {
        let outcome = supervisor().run(async { "SIGINT" }).await;
        assert_eq!(outcome, Outcome::Stopped);
    }

    #[tokio::test]
    async fn a_task_that_returns_early_ends_the_daemon_with_exit_1_and_stops_the_others() {
        let mut supervisor = supervisor();
        let task = obeying(&supervisor);
        supervisor.spawn("obeying", task);
        supervisor.spawn("short", async {});
        let outcome = supervisor.run(pending()).await;
        assert_eq!(outcome, Outcome::TaskEnded("short"));
        assert_eq!(outcome.exit_code(), 1);
    }

    #[tokio::test]
    async fn a_task_that_panics_ends_the_daemon_with_exit_1() {
        let mut supervisor = supervisor();
        supervisor.spawn("broken", async { panic!("broken on purpose") });
        let outcome = supervisor.run(pending()).await;
        assert_eq!(outcome, Outcome::TaskPanicked("broken"));
        assert_eq!(outcome.exit_code(), 1);
    }

    #[tokio::test]
    async fn a_task_that_ignores_the_stop_is_aborted_at_the_deadline_and_the_stop_still_exits_0() {
        let mut supervisor = supervisor();
        let task = obeying(&supervisor);
        supervisor.spawn("obeying", task);
        supervisor.spawn("stuck", pending());
        let started = Instant::now();
        let outcome = supervisor.run(async { "SIGTERM" }).await;
        assert_eq!(outcome, Outcome::DeadlineMissed(vec!["stuck"]));
        assert_eq!(outcome.exit_code(), 0);
        assert!(started.elapsed() >= SHORT);
        assert!(started.elapsed() < SHORT * 10);
    }

    #[test]
    fn the_deadline_is_ten_seconds() {
        assert_eq!(SHUTDOWN_DEADLINE, Duration::from_secs(10));
        assert_eq!(Outcome::NoSignals.exit_code(), 1);
    }
}
