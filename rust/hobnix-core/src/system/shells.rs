//! The shell of the browser terminal as a program on a terminal the caller made (ADR 0036 SA1; #1432 step 5b-2). The caller, the
//! daemon, makes the pty and gives its slave end in as an open file; this adapter finds the programs, starts the command line of
//! [`crate::terminal`] with that file as input and output in a process group of its own, signals it, and ends it so that no shell is
//! left. It knows nothing of ptys: a test gives it a socket instead.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::kill_group;
use super::program::Program;
use crate::terminal::Programs;
use std::ffi::OsString;
use std::fmt;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Where the programs are on a NixOS system when the `PATH` does not have them (as in `scripts/web_terminal.py`).
const SYSTEM_PROGRAMS: &str = "/run/current-system/sw/bin";
/// How long stopping a unit may take.
const STOP_LIMIT: Duration = Duration::from_secs(15);
/// How often an ending shell is looked at.
const POLL: Duration = Duration::from_millis(50);

/// What a signal to the shell is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSignal {
    /// The terminal is gone (`SIGHUP`).
    Hangup,
    /// The size of the terminal changed (`SIGWINCH`).
    WindowChange,
}

impl ShellSignal {
    fn word(self) -> &'static str {
        match self {
            ShellSignal::Hangup => "-HUP",
            ShellSignal::WindowChange => "-WINCH",
        }
    }
}

/// A shell that was started on a terminal.
pub trait Shell: fmt::Debug + Send {
    /// Whether the program has ended (and is collected).
    fn has_ended(&mut self) -> bool;

    /// Sends `signal` to the program.
    ///
    /// # Errors
    /// The `kill` program could not be run or did not find the program.
    fn signal(&mut self, signal: ShellSignal) -> Result<(), SystemError>;

    /// Ends the program so that nothing of it is left: hangs it up, waits `wait` for it, then kills it with what it started, and
    /// collects it.
    fn close(self: Box<Self>, wait: Duration);
}

/// The programs of the terminal and the start of a shell.
pub trait Shells: fmt::Debug + Send + Sync {
    /// Where `systemd-run`, `tmux` and `incus` are; None when `systemd-run` is not there.
    fn programs(&self) -> Option<Programs>;

    /// Starts `argv` with `terminal` as its input, output and error output, in a process group of its own and with the `PATH` and
    /// `TERM=xterm-256color` only.
    ///
    /// # Errors
    /// The program cannot be started.
    fn start_shell(
        &self,
        argv: &[String],
        terminal: OwnedFd,
    ) -> Result<Box<dyn Shell>, SystemError>;

    /// Runs `argv` to its end, at most `limit`, and drops what it prints; it fails quietly (the tmux server may run already).
    fn run_quietly(&self, argv: &[String], limit: Duration);

    /// Stops the transient unit `unit` (`<unit>.service`), so that no unit of a closed terminal is left; quietly when it is gone.
    fn stop_unit(&self, unit: &str);
}

/// The programs of this machine.
#[derive(Debug)]
pub struct ShellTool {
    search_path: OsString,
    programs: Option<Programs>,
    systemctl: Option<String>,
}

impl ShellTool {
    /// Looks the programs up once.
    pub fn new(config: &Config) -> ShellTool {
        let find = |name: &str| {
            config
                .program(name)
                .map(|program| program.path().display().to_string())
                .or_else(|| {
                    let fallback = format!("{SYSTEM_PROGRAMS}/{name}");
                    is_runnable(&fallback).then_some(fallback)
                })
        };
        let programs = find("systemd-run").map(|systemd_run| Programs {
            systemd_run,
            tmux: find("tmux").filter(|tmux| is_runnable(tmux)),
            incus: find("incus").unwrap_or_else(|| "incus".to_owned()),
        });
        ShellTool {
            search_path: config.search_path().to_os_string(),
            programs,
            systemctl: find("systemctl"),
        }
    }
}

fn is_runnable(path: &str) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

fn not_started(object: &str, error: std::io::Error) -> SystemError {
    SystemError::new(
        SystemName::Systemd,
        "start terminal",
        object,
        SystemErrorKind::NotFound,
    )
    .because(error)
}

impl Shells for ShellTool {
    fn programs(&self) -> Option<Programs> {
        self.programs.clone()
    }

    fn start_shell(
        &self,
        argv: &[String],
        terminal: OwnedFd,
    ) -> Result<Box<dyn Shell>, SystemError> {
        let (first, rest) = argv
            .split_first()
            .ok_or_else(|| not_started("no program", std::io::ErrorKind::InvalidInput.into()))?;
        let output = terminal
            .try_clone()
            .map_err(|error| not_started(first, error))?;
        let errors = terminal
            .try_clone()
            .map_err(|error| not_started(first, error))?;
        let child = Command::new(first)
            .args(rest)
            .env_clear()
            .env("PATH", &self.search_path)
            .env("TERM", "xterm-256color")
            .stdin(Stdio::from(terminal))
            .stdout(Stdio::from(output))
            .stderr(Stdio::from(errors))
            .process_group(0)
            .spawn()
            .map_err(|error| not_started(first, error))?;
        Ok(Box::new(Started {
            child,
            search_path: self.search_path.clone(),
        }))
    }

    fn stop_unit(&self, unit: &str) {
        if let Some(systemctl) = &self.systemctl {
            let argv = [
                systemctl.clone(),
                "stop".to_owned(),
                format!("{unit}.service"),
            ];
            self.run_quietly(&argv, STOP_LIMIT);
        }
    }

    fn run_quietly(&self, argv: &[String], limit: Duration) {
        let Some((first, rest)) = argv.split_first() else {
            return;
        };
        let started = Command::new(first)
            .args(rest)
            .env_clear()
            .env("PATH", &self.search_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        if let Ok(mut child) = started {
            let end = Instant::now() + limit;
            while Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(POLL);
            }
            stop(&mut child, &self.search_path);
        }
    }
}

/// A running shell.
#[derive(Debug)]
struct Started {
    child: Child,
    search_path: OsString,
}

impl Shell for Started {
    fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn signal(&mut self, signal: ShellSignal) -> Result<(), SystemError> {
        let failed = |error: std::io::Error| {
            SystemError::new(
                SystemName::Systemd,
                "signal terminal",
                self.child.id().to_string(),
                SystemErrorKind::NotFound,
            )
            .because(error)
        };
        let program = Program::find("kill", &self.search_path).ok_or_else(|| {
            failed(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no kill program in the PATH",
            ))
        })?;
        let status = Command::new(program.path())
            .args([signal.word(), "--", &self.child.id().to_string()])
            .env_clear()
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(failed)?;
        if status.success() {
            Ok(())
        } else {
            Err(failed(std::io::Error::other(format!(
                "kill failed, {status}"
            ))))
        }
    }

    fn close(mut self: Box<Self>, wait: Duration) {
        if self.signal(ShellSignal::Hangup).is_err() {
            // the program is killed below whatever the hang-up did
        }
        let end = Instant::now() + wait;
        while Instant::now() < end && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(POLL);
        }
        let search_path = self.search_path.clone();
        stop(&mut self.child, &search_path);
    }
}

/// Kills the program and what it started, and collects it; one that ended already is only collected.
fn stop(child: &mut Child, search_path: &OsString) {
    if matches!(child.try_wait(), Ok(None)) {
        if kill_group(child.id(), search_path).is_err() {
            // the program itself is killed next; what it started may run on, and nobody waits for an answer
        }
        if child.kill().is_err() {
            // already gone
        }
    }
    if child.wait().is_err() {
        // nothing more can be done to it
    }
}

#[cfg(test)]
mod tests;
