//! `hobnix job run <id>`: what the unit `hs-job-<id>` of a core job runs (ADR 0038 JR2, JR3). It reads the job's details and runs
//! its change. Nothing goes to standard output; each record write or signal that failed on the way is one line `hobnix: <problem>`
//! on standard error, which the journal of the unit keeps (JR20).
//!
//! `hobnix job stop <id> --by <name>` stops a core job by the class of its running step (JR18); `--plan` only answers. One line on
//! standard output: `stopped` or `at-safe-point`; a refusal is `hobnix: <reason>` on standard error and exit 1.
//!
//! `hobnix job unsafe` lists the running core jobs an update must not cut off (JR19): one line `<id>\t<operation>\t<class>` each
//! (an empty field is `-`), nothing when none; a store that cannot be read is `hobnix: <reason>` on standard error and exit 1.

use crate::{jobs, output};
use hobnix_core::runner::{
    KernelLocker, LogEvents, Outcome, Stopping, StoreBook, UnsafeJob, run_job, stop_job,
    unsafe_jobs,
};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};

/// The exit code of a job that failed or was refused.
const EXIT_FAILED: u8 = 1;

const USAGE: &str = "usage: hobnix job run <id> | hobnix job stop <id> --by <name> | hobnix job stop <id> --plan | hobnix job unsafe";

/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
enum Command<'a> {
    /// `run <id>`.
    Run(&'a str),
    /// `stop <id> --by <name>` (Some) or `stop <id> --plan` (None).
    Stop(&'a str, Option<&'a str>),
    /// `unsafe`.
    Unsafe,
}

fn command_of(args: &[String]) -> Result<Command<'_>> {
    match args {
        [run, id] if run == "run" => Ok(Command::Run(id)),
        [word] if word == "unsafe" => Ok(Command::Unsafe),
        [stop, id, by, name] if stop == "stop" && by == "--by" => Ok(Command::Stop(id, Some(name))),
        [stop, id, plan] if stop == "stop" && plan == "--plan" => Ok(Command::Stop(id, None)),
        _ => Err(Error::refused(USAGE)),
    }
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match command_of(args)? {
        Command::Run(job) => run_one(job, config),
        Command::Stop(job, by) => stop_one(job, by, config),
        Command::Unsafe => list_unsafe(config),
    }
}

/// A field of a tab-separated line: `-` when empty.
fn field(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

/// The line of one job: `<id>\t<operation>\t<class>`.
fn unsafe_line(job: &UnsafeJob) -> String {
    format!(
        "{}\t{}\t{}",
        field(&job.job),
        field(&job.operation),
        field(job.class)
    )
}

fn list_unsafe(config: &Config) -> Result<u8> {
    let store = jobs::open_store()?;
    let host = Host::from_config(config);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let found = unsafe_jobs(&host, &book)?;
    let mut written = Ok(());
    for job in &found {
        written = written.and_then(|()| output::line(unsafe_line(job)));
    }
    Ok(output::exit_with(written, EXIT_OK))
}

fn stop_one(job: &str, by: Option<&str>, config: &Config) -> Result<u8> {
    let store = jobs::open_store()?;
    let host = Host::from_config(config);
    let stopping = stop_job(
        job,
        by.unwrap_or(""),
        by.is_some(),
        &host,
        &StoreBook {
            store: &store,
            host: &host,
        },
        &LogEvents { host: &host },
    )?;
    let word = match stopping {
        Stopping::Stopped => "stopped",
        Stopping::AtNextSafePoint => "at-safe-point",
    };
    Ok(output::exit_with(output::line(word), EXIT_OK))
}

fn run_one(job: &str, config: &Config) -> Result<u8> {
    let store = jobs::open_store()?;
    let host = Host::from_config(config);
    // the passwords systemd handed to the unit, by the path of their folder; a line never holds one (JR16)
    let credentials = config.credentials_directory();
    // the job takes the same kernel locks as the shell commands (ADR 0038 JR6)
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host: &host,
    };
    let ended = run_job(
        job,
        StoreBook {
            store: &store,
            host: &host,
        },
        &host,
        credentials,
        &locker,
    )?;
    let mut written = Ok(());
    for problem in &ended.problems {
        // the first line that could not be written decides the exit code; the others are still tried
        written = written.and(output::error_line(format_args!("hobnix: {problem}")));
    }
    Ok(output::exit_with(written, exit_code(&ended.outcome)))
}

/// The exit code of the unit (ADR 0038 JR23): not 0 makes systemd push the failure, so a cancel and a skip (no push, owner answer
/// 3 of #1339) end with 0.
fn exit_code(outcome: &Outcome) -> u8 {
    match outcome {
        Outcome::Done | Outcome::Cancelled | Outcome::Skipped(_) => EXIT_OK,
        Outcome::Failed(_) | Outcome::Refused(_) => EXIT_FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn only_run_and_the_two_stop_forms_are_taken() {
        assert_eq!(
            command_of(&words("run 20261203-120000-x-abcd")).unwrap(),
            Command::Run("20261203-120000-x-abcd")
        );
        assert_eq!(
            command_of(&words("stop 20261203-120000-x-abcd --by bob")).unwrap(),
            Command::Stop("20261203-120000-x-abcd", Some("bob"))
        );
        assert_eq!(
            command_of(&words("stop 20261203-120000-x-abcd --plan")).unwrap(),
            Command::Stop("20261203-120000-x-abcd", None)
        );
        assert_eq!(command_of(&words("unsafe")).unwrap(), Command::Unsafe);
        for bad in [
            "",
            "run",
            "run a b",
            "start a",
            "a run",
            "stop a",
            "stop a --by",
            "stop a --as bob",
            "stop a --plan x",
            "unsafe x",
        ] {
            let error = command_of(&words(bad)).unwrap_err();
            assert!(matches!(error, Error::Refused(_)), "{bad}");
            assert_eq!(error.message(), USAGE);
        }
        let config = Config::from_env();
        assert!(run(&words("run"), &config).is_err());
    }

    #[test]
    fn a_cancel_ends_with_0_and_a_failure_with_1() {
        assert_eq!(exit_code(&Outcome::Done), 0);
        assert_eq!(exit_code(&Outcome::Cancelled), 0);
        assert_eq!(exit_code(&Outcome::Skipped("a pool change".to_string())), 0);
        assert_eq!(exit_code(&Outcome::Failed(Error::failed("x"))), 1);
        assert_eq!(exit_code(&Outcome::Refused(Error::refused("x"))), 1);
    }

    #[test]
    fn an_unsafe_line_has_three_fields_and_an_empty_one_is_a_dash() {
        let job = UnsafeJob {
            job: "20261203-120000-x-abcd".to_string(),
            operation: String::new(),
            class: "never",
        };
        assert_eq!(unsafe_line(&job), "20261203-120000-x-abcd\t-\tnever");
    }
}
