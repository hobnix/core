//! Followers (ADR 0036 SA7): a program that watches something and prints one line per change, such as `busctl monitor`. The handle
//! yields its lines, each cut at [`LINE_LIMIT`] bytes, through a bounded queue that a thread of its own fills; dropping the handle
//! kills the program and waits for it. Reconnecting after the program ended is the caller's job.

use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{Stderr, kill_group};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// The most bytes of one line that are kept; the rest of a longer line is dropped.
pub const LINE_LIMIT: usize = 64 << 10;
/// Lines waiting for the caller; a full queue holds the reader back, and the program waits in its pipe.
const QUEUE: usize = 64;

/// What a follower gave within the time a caller waited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// One line, without its line end, cut at [`LINE_LIMIT`]; bytes that are not UTF-8 are replaced.
    Line(String),
    /// No line in that time; the program still runs.
    Nothing,
    /// The program closed its output: no line comes any more.
    Ended,
}

/// A watched stream of lines. Dropping it stops what it follows.
pub trait LineFollower: fmt::Debug + Send {
    /// The next line, waiting at most `wait` for it.
    fn next_line(&mut self, wait: Duration) -> Followed;
}

/// What a follower is started with.
pub(crate) struct Watch<'a> {
    pub(crate) program: &'a Program,
    pub(crate) args: &'a [&'a str],
    pub(crate) search_path: &'a OsStr,
    pub(crate) env: &'a [(&'a str, &'a OsStr)],
    /// For the error when it cannot start.
    pub(crate) system: SystemName,
    pub(crate) action: &'static str,
    pub(crate) object: &'a str,
    /// The program starts in a group of its own, and what it started goes with it when the follower is dropped (a script that runs a
    /// follower of its own, such as `hs sys ... follow`).
    pub(crate) in_group: bool,
    /// Where the error output of the program goes.
    pub(crate) errors: Stderr,
}

/// A running program whose output is followed.
#[derive(Debug)]
pub(crate) struct Follower {
    child: Child,
    lines: Receiver<String>,
    /// The `PATH` that finds `kill`, when the program has a group of its own.
    group: Option<OsString>,
}

impl Follower {
    /// Starts the program with a cleared environment (`PATH`, `LC_ALL=C` and `watch.env`), no input, and the error output as `watch.errors` says.
    pub(crate) fn start(watch: &Watch<'_>) -> Result<Follower, SystemError> {
        let mut command = Command::new(watch.program.path());
        if watch.in_group {
            // 0: a new group with the id of the program, which can be killed as a whole
            command.process_group(0);
        }
        let mut child = command
            .args(watch.args)
            .env_clear()
            .env("PATH", watch.search_path)
            .env("LC_ALL", "C")
            .envs(watch.env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(match watch.errors {
                Stderr::Dropped => Stdio::null(),
                Stderr::Terminal => Stdio::inherit(),
            })
            .spawn()
            .map_err(|error| {
                let program = watch.program.path().display().to_string();
                SystemError::new(
                    watch.system,
                    watch.action,
                    program,
                    SystemErrorKind::NotFound,
                )
                .because(error)
            })?;
        let Some(output) = child.stdout.take() else {
            // a piped output is always there; without one the program is stopped and counts as not started
            stop(&mut child);
            return Err(SystemError::new(
                watch.system,
                watch.action,
                watch.object,
                SystemErrorKind::Exited(None),
            ));
        };
        let (sender, lines) = mpsc::sync_channel(QUEUE);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(output);
            // the end of the output, a read error, or a caller that dropped the handle end the thread
            while let Ok(Some(line)) = read_line(&mut reader, LINE_LIMIT) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Follower {
            child,
            lines,
            group: watch.in_group.then(|| watch.search_path.to_os_string()),
        })
    }
}

impl Follower {
    /// Waits for the program to end and gives its exit code (None: a signal ended it, or waiting failed). Call it after the lines ended.
    pub(crate) fn finish(&mut self) -> Option<i32> {
        self.child.wait().ok().and_then(|status| status.code())
    }
}

impl LineFollower for Follower {
    fn next_line(&mut self, wait: Duration) -> Followed {
        match self.lines.recv_timeout(wait) {
            Ok(line) => Followed::Line(line),
            Err(RecvTimeoutError::Timeout) => Followed::Nothing,
            Err(RecvTimeoutError::Disconnected) => Followed::Ended,
        }
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        if let Some(path) = &self.group
            && kill_group(self.child.id(), path).is_err()
        {
            // the program itself is still stopped below; what it started may run on, and nobody waits for an answer
        }
        stop(&mut self.child);
    }
}

/// Kills the program and collects it, so that no zombie stays; one that ended already is only collected.
fn stop(child: &mut Child) {
    let killed = child.kill();
    let collected = child.wait();
    if killed.is_err() || collected.is_err() {
        // nothing more can be done to the program, and nobody waits for an answer
    }
}

/// The next line of `source` without its line end, keeping at most `limit` bytes of it; None at the end of the output.
fn read_line(source: &mut impl BufRead, limit: usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let mut is_any = false;
    loop {
        let buffer = match source.fill_buf() {
            Ok(buffer) => buffer,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if buffer.is_empty() {
            return Ok(is_any.then(|| String::from_utf8_lossy(&line).into_owned()));
        }
        is_any = true;
        let end = buffer.iter().position(|byte| *byte == b'\n');
        let content = end.unwrap_or(buffer.len());
        let room = limit.saturating_sub(line.len());
        line.extend(buffer.iter().take(content.min(room)).copied());
        let used = end.map_or(content, |end| end.saturating_add(1));
        source.consume(used);
        if end.is_some() {
            return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::Instant;

    /// The lines `read_line` gives for `bytes`.
    fn lines_of(bytes: impl Read, limit: usize) -> Vec<String> {
        let mut reader = BufReader::new(bytes);
        let mut lines = Vec::new();
        while let Ok(Some(line)) = read_line(&mut reader, limit) {
            lines.push(line);
        }
        lines
    }

    #[test]
    fn lines_are_split_and_cut_at_the_limit() {
        assert_eq!(lines_of(&b"a\nbc\n\nlast"[..], 8), ["a", "bc", "", "last"]);
        assert_eq!(lines_of(&b"0123456789\nx\n"[..], 4), ["0123", "x"]);
        assert_eq!(lines_of(&b""[..], 4), Vec::<String>::new());
        assert_eq!(lines_of(&b"\xff\n"[..], 4), ["\u{fffd}"]);
    }

    #[test]
    fn an_absurdly_long_line_keeps_only_the_limit() {
        let long = vec![b'x'; 1 << 20];
        let lines = lines_of(&long[..], LINE_LIMIT);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines.first().map(String::len), Some(LINE_LIMIT));
    }

    fn sh(script: &str) -> Follower {
        let path = std::env::var("PATH").expect("PATH");
        let program = Program::find("sh", OsStr::new(&path)).expect("sh");
        Follower::start(&Watch {
            program: &program,
            args: &["-c", script],
            search_path: OsStr::new(&path),
            env: &[],
            system: SystemName::Systemd,
            action: "monitor",
            object: "units",
            in_group: false,
            errors: Stderr::Dropped,
        })
        .expect("started")
    }

    #[test]
    fn a_follower_yields_the_lines_then_the_end() {
        let mut follower = sh("printf 'one\\ntwo\\n'");
        let wait = Duration::from_secs(5);
        assert_eq!(follower.next_line(wait), Followed::Line("one".into()));
        assert_eq!(follower.next_line(wait), Followed::Line("two".into()));
        assert_eq!(follower.next_line(wait), Followed::Ended);
    }

    #[test]
    fn a_quiet_program_gives_nothing_and_dropping_it_stops_it() {
        let mut follower = sh("sleep 60");
        assert_eq!(
            follower.next_line(Duration::from_millis(50)),
            Followed::Nothing
        );
        let started = Instant::now();
        drop(follower);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
