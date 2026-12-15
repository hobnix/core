//! The one process runner (ADR 0036 SA6): an absolute program path, arguments as a list, a cleared environment with `PATH`,
//! `LC_ALL=C` and named variables only, a time limit, bounded output, and the program always waited for. A program stopped at its
//! time limit is stopped together with what it started.

use super::error::{SystemError, SystemErrorKind, SystemName};
use super::program::Program;
use crate::Secret;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often the runner looks whether a program with a time limit has ended.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How many bytes of error output are kept. An error shows one short line of it.
const KEPT_ERRORS_LIMIT: usize = 16 << 10;
/// Ends kept error output that is not all the program wrote.
const CUT_MARK: &[u8] = b"[cut]";

/// What a program reads. A secret reaches a program this way only.
#[derive(Debug)]
pub(crate) enum Stdin<'a> {
    /// Nothing: the program reads an end of file.
    Closed,
    /// The terminal (or whatever this process reads).
    Terminal,
    /// This text, then the end of the input.
    Secret(&'a Secret),
}

/// Where error output goes that the runner does not keep, so that no error can show it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Stderr {
    Dropped,
    /// To the terminal (or wherever this process writes its errors).
    Terminal,
}

/// What a program reads and where its error output goes. The two are one choice, so that the runner cannot be asked to keep the
/// error output of a program that is given a secret: such text could repeat it.
#[derive(Debug)]
pub(crate) enum Streams<'a> {
    /// The program reads nothing, and its error output is kept in [`Finished::stderr`]. Only for a program whose error output
    /// cannot hold a secret.
    KeptErrors,
    /// The error output is not kept.
    Unkept { stdin: Stdin<'a>, stderr: Stderr },
}

impl Streams<'_> {
    fn input(&self) -> Stdio {
        match self {
            Streams::KeptErrors
            | Streams::Unkept {
                stdin: Stdin::Closed,
                ..
            } => Stdio::null(),
            Streams::Unkept {
                stdin: Stdin::Terminal,
                ..
            } => Stdio::inherit(),
            Streams::Unkept {
                stdin: Stdin::Secret(_),
                ..
            } => Stdio::piped(),
        }
    }

    fn errors(&self) -> Stdio {
        match self {
            Streams::KeptErrors => Stdio::piped(),
            Streams::Unkept {
                stderr: Stderr::Dropped,
                ..
            } => Stdio::null(),
            Streams::Unkept {
                stderr: Stderr::Terminal,
                ..
            } => Stdio::inherit(),
        }
    }

    /// What is written to the program.
    fn secret(&self) -> Option<&Secret> {
        match self {
            Streams::Unkept {
                stdin: Stdin::Secret(secret),
                ..
            } => Some(secret),
            Streams::KeptErrors | Streams::Unkept { .. } => None,
        }
    }
}

/// The user and the group a program runs as, instead of those of this process. Only a process that runs as root can ask for it. The
/// standard library drops the groups this process has when it changes from root, so the program has none beside its own group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunAs {
    pub(crate) uid: u32,
    pub(crate) gid: u32,
}

/// One start of one program.
#[derive(Debug)]
pub(crate) struct Call<'a> {
    pub(crate) program: &'a Program,
    pub(crate) args: &'a [&'a str],
    /// The `PATH` the program gets.
    pub(crate) search_path: &'a OsStr,
    /// The other variables the program gets, beside `PATH` and `LC_ALL=C`. Never a secret.
    pub(crate) env: &'a [(&'a str, &'a OsStr)],
    pub(crate) streams: Streams<'a>,
    /// None only for a change whose method doc says so.
    pub(crate) time_limit: Option<Duration>,
    /// How many bytes of standard output are kept; the rest is read and dropped.
    pub(crate) output_limit: usize,
    /// None: the program runs as this process does.
    pub(crate) run_as: Option<RunAs>,
}

/// A program that ran to its end, whatever its exit code says: callers give the codes their meaning.
#[derive(Debug)]
pub(crate) struct Finished {
    /// None when a signal ended the program.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    /// True when `stdout` is not all the program wrote: it passed the limit, or it could not be read to the end.
    pub(crate) is_stdout_cut: bool,
    /// Empty unless [`Streams::KeptErrors`]; ends with `[cut]` when it is not all the program wrote.
    pub(crate) stderr: Vec<u8>,
}

/// One output of a program as far as it was kept.
#[derive(Debug, Default)]
struct Kept {
    bytes: Vec<u8>,
    is_cut: bool,
}

impl Kept {
    fn into_marked_bytes(mut self) -> Vec<u8> {
        if self.is_cut {
            self.bytes.extend_from_slice(CUT_MARK);
        }
        self.bytes
    }
}

/// The pipes of a program, each served by a thread of its own.
struct Pipes {
    input: Receiver<io::Result<()>>,
    output: Receiver<Kept>,
    errors: Receiver<Kept>,
}

/// What went through the pipes of a program.
struct Exchange {
    written: io::Result<()>,
    output: Kept,
    errors: Kept,
}

/// Runs the program of `call` and waits for it. `system`, `action` and `object` name the call in an error.
///
/// A program with a time limit starts in a process group of its own. Past the limit the whole group is killed and the program
/// waited for. The limit also covers its output and input: when a process the program left behind keeps one open past the limit,
/// the group is killed too. A call that ends in time kills nothing. A process that left the group is not reached: one under
/// `timeout` (which makes a group of its own), one after `setsid`, or one that systemd runs, such as a job.
///
/// Signals of the terminal (Ctrl-C) go to the foreground group only, so they do not reach a program with a time limit; when this
/// process ends before the program does, nothing stops that program at its limit any more. It cannot ask on the terminal either.
pub(crate) fn run(
    call: &Call<'_>,
    system: SystemName,
    action: &'static str,
    object: &str,
) -> Result<Finished, SystemError> {
    let failure = |kind| SystemError::new(system, action, object, kind);
    let mut child = command(call).spawn().map_err(|error| {
        let program = call.program.path().display().to_string();
        SystemError::new(system, action, program, SystemErrorKind::NotFound).because(error)
    })?;
    let deadline = call
        .time_limit
        .and_then(|limit| Instant::now().checked_add(limit));
    let pipes = Pipes {
        input: feed(&mut child, &call.streams),
        output: collect(child.stdout.take(), call.output_limit),
        errors: collect(child.stderr.take(), KEPT_ERRORS_LIMIT),
    };
    let late = || failure(SystemErrorKind::TimedOut);
    // Output and input come first and the program is collected last: until it is collected, its id, which is also the id of its
    // group, cannot go to another process. Something else may collect it (the kernel does when SIGCHLD is ignored); `stopped`
    // looks for that before it kills.
    let Some(exchange) = exchanged(&pipes, deadline) else {
        return Err(stopped(&mut child, call.search_path, late()));
    };
    let status = match wait_until(&mut child, deadline) {
        Ok(Some(status)) => status,
        Ok(None) => return Err(stopped(&mut child, call.search_path, late())),
        // whether the program is still there to be collected is not known, so nothing is killed by its id
        Err(error) => {
            let reason = format!("waiting for the program failed: {error}");
            return Err(failure(SystemErrorKind::Exited(None)).because(may_run_on(&reason)));
        }
    };
    // a program that did not take all of its input did not do what it was asked, whatever its exit code says
    exchange
        .written
        .map_err(|error| failure(SystemErrorKind::Exited(status.code())).because(error))?;
    Ok(Finished {
        code: status.code(),
        stdout: exchange.output.bytes,
        is_stdout_cut: exchange.output.is_cut,
        stderr: exchange.errors.into_marked_bytes(),
    })
}

/// The kept outputs and how writing the input went; None when one of the three is not over by `deadline`.
fn exchanged(pipes: &Pipes, deadline: Option<Instant>) -> Option<Exchange> {
    // the threads do not panic, so a thread that ended without an answer cannot happen; it counts as an answer that is not whole
    let lost_output = || Kept {
        bytes: Vec::new(),
        is_cut: true,
    };
    let lost_input = Err(io::Error::other("the input writer ended early"));
    Some(Exchange {
        output: receive(&pipes.output, deadline, lost_output())?,
        errors: receive(&pipes.errors, deadline, lost_output())?,
        written: receive(&pipes.input, deadline, lost_input)?,
    })
}

fn command(call: &Call<'_>) -> Command {
    let mut command = Command::new(call.program.path());
    command
        .args(call.args)
        .env_clear()
        .env("PATH", call.search_path)
        .env("LC_ALL", "C")
        .envs(call.env.iter().copied())
        .stdin(call.streams.input())
        .stdout(Stdio::piped())
        .stderr(call.streams.errors());
    if let Some(run_as) = call.run_as {
        command.uid(run_as.uid).gid(run_as.gid);
    }
    if call.time_limit.is_some() {
        // 0: a new group with the id of the program, which can be killed as a whole
        command.process_group(0);
    }
    command
}

/// Runs `work` on a thread of its own. The answer comes on the receiver; a caller that gave up drops it.
fn in_background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if sender.send(work()).is_err() {
            // the time limit of the call passed and nobody waits for the answer
        }
    });
    receiver
}

/// The answer of a background thread, `lost` when it ended without one; None when it is not there by `deadline`.
fn receive<T>(answer: &Receiver<T>, deadline: Option<Instant>, lost: T) -> Option<T> {
    let received = match deadline {
        Some(deadline) => answer.recv_timeout(deadline.saturating_duration_since(Instant::now())),
        None => answer.recv().map_err(RecvTimeoutError::from),
    };
    match received {
        Ok(value) => Some(value),
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => Some(lost),
    }
}

/// Writes the secret, if there is one, to the program and closes its input, while the caller watches the clock.
fn feed(child: &mut Child, streams: &Streams<'_>) -> Receiver<io::Result<()>> {
    let secret = streams.secret().map(|secret| Secret::new(secret.expose()));
    let pipe = child.stdin.take();
    in_background(move || match (secret, pipe) {
        // the pipe is dropped at the end of this arm, which ends the input of the program
        (Some(secret), Some(mut pipe)) => pipe.write_all(secret.expose().as_bytes()),
        _ => Ok(()),
    })
}

/// Reads one output to its end, keeping at most `limit` bytes. An output without a pipe gives nothing.
fn collect(pipe: Option<impl Read + Send + 'static>, limit: usize) -> Receiver<Kept> {
    in_background(move || pipe.map_or_else(Kept::default, |pipe| read_bounded(pipe, limit)))
}

fn read_bounded(mut source: impl Read, limit: usize) -> Kept {
    let mut kept = Kept::default();
    let mut chunk = [0u8; 8192];
    loop {
        let read = match source.read(&mut chunk) {
            Ok(0) => return kept,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                kept.is_cut = true;
                return kept;
            }
        };
        let room = limit.saturating_sub(kept.bytes.len());
        kept.is_cut |= read > room;
        kept.bytes
            .extend(chunk.iter().take(read.min(room)).copied());
    }
}

/// The exit status of a program that ends by `deadline`; Ok(None) when it does not. Without a deadline it waits as long as it takes.
fn wait_until(child: &mut Child, deadline: Option<Instant>) -> io::Result<Option<ExitStatus>> {
    let Some(deadline) = deadline else {
        return child.wait().map(Some);
    };
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// Stops a program with a time limit, which has a group of its own, and gives `error` back; when what the program started could
/// not be stopped too, the cause of the error says so.
fn stopped(child: &mut Child, search_path: &OsStr, error: SystemError) -> SystemError {
    if !is_uncollected(child.id()) {
        // The id may be a stranger's by now, so neither the group nor the program is signalled. Between this look and a kill the
        // program could still be collected; a stranger would then need that very id within that moment.
        return error.because(may_run_on("the program was collected elsewhere"));
    }
    let group = kill_group(child.id(), search_path);
    // the program itself, also when the group could not be killed
    stop(child);
    match group {
        Ok(()) => error,
        Err(reason) => error.because(may_run_on(&format!(
            "its process group was not killed: {reason}"
        ))),
    }
}

/// The cause of an error after which something the program started may be left.
fn may_run_on(reason: &str) -> io::Error {
    io::Error::other(format!("processes it started may still run, {reason}"))
}

/// True while the process `id` is a child of this one that nobody has collected, running or ended.
fn is_uncollected(id: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|stat| {
        // `<id> (<name>) <state> <parent> ...`; the name may hold spaces and brackets
        stat.rsplit_once(") ")
            .and_then(|(_, fields)| fields.split(' ').nth(1))
            .and_then(|parent| parent.parse().ok())
            == Some(std::process::id())
    })
}

/// Kills every process in the group that `leader` leads, with the system tool: the standard library signals one process only, and
/// the system call for a group is unsafe code. The caller must not have collected the leader yet. `kill` waits for nothing, so it
/// has no time limit.
pub(crate) fn kill_group(leader: u32, search_path: &OsStr) -> io::Result<()> {
    let program = Program::find("kill", search_path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no kill program in the PATH"))?;
    let status = Command::new(program.path())
        // this spelling: procps does not take a group after `-s KILL`; util-linux, coreutils and procps all take this one
        .args(["-KILL", "--", &format!("-{leader}")])
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("kill failed, {status}")))
    }
}

/// Kills the program and collects it, so that no zombie stays.
fn stop(child: &mut Child) {
    let killed = child.kill();
    let collected = child.wait();
    if killed.is_err() || collected.is_err() {
        // nothing more can be done to the program, and the caller already gets the error that led here
    }
}

#[cfg(test)]
mod tests;
