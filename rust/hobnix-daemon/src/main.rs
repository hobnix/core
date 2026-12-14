//! `hobnixd`, the Hobnix daemon (ADR 0033, hobnix/core#1341). One binary, one mode per first word (ADR 0033 D5): `daemon` (also no
//! word) is the root daemon of the job monitor and the background programs. `web` is the web server without root (#1429, `hobnix_daemon::web`);
//! `web-values` writes its start file as root before it starts (`ExecStartPre=+`).
//! The binary writes only journal lines; nothing of the CLI or of a job needs it to run.

use hobnix_core::events::notify::NotifyPaths;
use hobnix_core::jobs::Store;
use hobnix_core::live::settings::Settings;
use hobnix_core::log::Level;
use hobnix_core::system::{Config, Host};
use hobnix_daemon::journal::Journal;
use hobnix_daemon::monitor::{self, Monitor, Timing};
use hobnix_daemon::supervisor::{Outcome, SHUTDOWN_DEADLINE, StopSignals, Supervisor};
use hobnix_daemon::{live, notifier, pokes, unit_watch, watchdog};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// Pokes waiting for the monitor (CODE-PRACTICES "async and daemon": bounded queues of 64).
const POKE_QUEUE: usize = 64;

/// The exit code of words the binary does not know.
const EXIT_USAGE: u8 = 2;

/// The exit code when the runtime cannot be built.
const EXIT_FAILED: u8 = 1;

/// How long the runtime waits for blocking work after the tasks were joined or aborted.
const RUNTIME_DEADLINE: Duration = Duration::from_secs(1);

/// What the binary runs, from its first word.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// The root daemon.
    Daemon,
    /// The web server without root (#1429).
    Web,
    /// The start file of the web server, written by root.
    WebValues,
}

/// The mode the words name, or the words when they name none.
fn mode(args: &[String]) -> Result<Mode, String> {
    match args {
        [] => Ok(Mode::Daemon),
        [word] if word == "daemon" => Ok(Mode::Daemon),
        [word] if word == "web" => Ok(Mode::Web),
        [word] if word == "web-values" => Ok(Mode::WebValues),
        _ => Err(args.join(" ")),
    }
}

fn main() -> ExitCode {
    let config = Config::from_env();
    let journal = Journal::new(config.log_level());
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match mode(&args) {
        Ok(Mode::Daemon) => ExitCode::from(daemon(&config, journal)),
        Ok(Mode::Web) => ExitCode::from(hobnix_daemon::web::run(journal)),
        Ok(Mode::WebValues) => ExitCode::from(hobnix_daemon::web::write_start_values(journal)),
        Err(words) => {
            journal.write(Level::Error, "refused", &[("unknown_words", &words)]);
            ExitCode::from(EXIT_USAGE)
        }
    }
}

/// The root daemon: one start line, then the supervisor until a stop signal or a task that ends.
fn daemon(config: &Config, journal: Journal) -> u8 {
    let host = Host::from_config(config);
    // the uptime tells a start at boot from a restart later
    let uptime = host
        .kernel()
        .uptime_seconds()
        .map_or_else(|_| "-".to_string(), |seconds| format!("{seconds:.0}"));
    journal.write(
        Level::Info,
        "start",
        &[
            ("version", hobnix_core::version()),
            ("uptime_seconds", &uptime),
        ],
    );
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            journal.write(
                Level::Error,
                "runtime_failed",
                &[("error", &error.to_string())],
            );
            return EXIT_FAILED;
        }
    };
    let outcome = runtime.block_on(async {
        let signals = match StopSignals::new() {
            Ok(signals) => signals,
            Err(error) => {
                journal.write(
                    Level::Error,
                    "signals_failed",
                    &[("error", &error.to_string())],
                );
                return Outcome::NoSignals;
            }
        };
        let mut supervisor = Supervisor::new(journal, SHUTDOWN_DEADLINE);
        start_actors(&mut supervisor, config, host, journal);
        supervisor.run(signals.recv()).await
    });
    runtime.shutdown_timeout(RUNTIME_DEADLINE);
    outcome.exit_code()
}

/// The live collector, when machine.toml has `daemonLiveCollect` (`HS_DAEMON_LIVE_COLLECT`): the unit `hs-live` does not run then.
fn start_live_collector(
    supervisor: &mut Supervisor,
    config: &Config,
    host: &Arc<Host>,
    journal: Journal,
) {
    if config.daemon_live_collect() {
        let settings = Settings::from_config(config);
        let (host, token) = (Arc::clone(host), supervisor.shutdown_token());
        supervisor.spawn(
            "live-collector",
            live::start(settings, host, journal, token),
        );
    }
}

/// The job monitor with its poke socket, the unit watcher when machine.toml has `daemonUnitWatch` (`HS_DAEMON_UNIT_WATCH`), the event
/// notifier when it has `daemonEventNotify` (`HS_DAEMON_EVENT_NOTIFY`), the live collector when it has `daemonLiveCollect`
/// (`HS_DAEMON_LIVE_COLLECT`), the web
/// socket when the unit names one, and systemd's watchdog last, so that `READY=1` comes once the others were started.
fn start_actors(supervisor: &mut Supervisor, config: &Config, host: Host, journal: Journal) {
    let store = Arc::new(Store::new(config.jobs_folder()).mirrored_to_history(config));
    let (sender, receiver) = mpsc::channel(POKE_QUEUE);
    let host = Arc::new(host);
    if config.daemon_unit_watch() {
        let watch = unit_watch::run(
            Arc::clone(&host),
            config.unit_topics_file(),
            sender.clone(),
            supervisor.shutdown_token(),
            journal,
        );
        supervisor.spawn("unit-watch", watch);
    }
    let mut topics = None;
    if config.daemon_event_notify() {
        let (poke_sender, poke_receiver) = mpsc::channel(POKE_QUEUE);
        topics = Some(poke_sender);
        let paths = NotifyPaths::from_config(config);
        let notify = notifier::run(
            Arc::clone(&host),
            paths,
            poke_receiver,
            supervisor.shutdown_token(),
            journal,
        );
        supervisor.spawn("event-notify", notify);
    }
    start_live_collector(supervisor, config, &host, journal);
    let monitor = Monitor::new(store, host, journal, Timing::STANDARD);
    // the time of the monitor's last completed look: the watchdog is fed only while it is recent
    let (looked, progress) = watch::channel(Instant::now());
    supervisor.spawn(
        "job-monitor",
        monitor::run(monitor, receiver, supervisor.shutdown_token(), looked),
    );
    supervisor.spawn(
        "poke-socket",
        pokes::run(
            config.daemon_socket(),
            sender,
            topics,
            supervisor.shutdown_token(),
            journal,
        ),
    );
    hobnix_daemon::web_socket::start(supervisor, config, journal);
    let socket = config.notify_socket().map(str::to_string);
    supervisor.spawn(
        "watchdog",
        watchdog::run(
            socket,
            config.watchdog_interval(),
            progress,
            supervisor.shutdown_token(),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn no_word_and_the_word_daemon_run_the_daemon() {
        assert_eq!(mode(&words(&[])), Ok(Mode::Daemon));
        assert_eq!(mode(&words(&["daemon"])), Ok(Mode::Daemon));
    }

    #[test]
    fn the_word_web_runs_the_web_server() {
        assert_eq!(mode(&words(&["web"])), Ok(Mode::Web));
        assert_eq!(mode(&words(&["web-values"])), Ok(Mode::WebValues));
    }

    #[test]
    fn other_words_are_refused_with_the_words() {
        assert_eq!(mode(&words(&["values"])), Err("values".to_string()));
        assert_eq!(
            mode(&words(&["web-values", "extra"])),
            Err("web-values extra".to_string())
        );
        assert_eq!(
            mode(&words(&["web", "extra"])),
            Err("web extra".to_string())
        );
        assert_eq!(
            mode(&words(&["daemon", "extra"])),
            Err("daemon extra".to_string())
        );
    }
}
