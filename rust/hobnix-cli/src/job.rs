//! `hobnix job run <id>`: what the unit `hs-job-<id>` of a core job runs (ADR 0038 JR2, JR3). It reads the job's details and runs
//! its change. Nothing goes to standard output; each record write or signal that failed on the way is one line `hobnix: <problem>`
//! on standard error, which the journal of the unit keeps (JR20).

use crate::{jobs, output};
use hobnix_core::runner::{KernelLocker, Outcome, StoreBook, run_job};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};

/// The exit code of a job that failed or was refused.
const EXIT_FAILED: u8 = 1;

/// The job id of `run <id>`, the only form there is.
fn job_of(args: &[String]) -> Result<&str> {
    match args {
        [run, id] if run == "run" => Ok(id),
        _ => Err(Error::refused("usage: hobnix job run <id>")),
    }
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let job = job_of(args)?;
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
        StoreBook { store: &store },
        &host,
        credentials,
        &locker,
    )?;
    let mut written = Ok(());
    for problem in &ended.problems {
        // the first line that could not be written decides the exit code; the others are still tried
        written = written.and(output::error_line(format_args!("hobnix: {problem}")));
    }
    let code = match ended.outcome {
        Outcome::Done | Outcome::Cancelled | Outcome::Skipped(_) => EXIT_OK,
        Outcome::Failed(_) | Outcome::Refused(_) => EXIT_FAILED,
    };
    Ok(output::exit_with(written, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn only_run_with_one_id_is_taken() {
        assert_eq!(
            job_of(&words("run 20261203-120000-x-abcd")).unwrap(),
            "20261203-120000-x-abcd"
        );
        for bad in ["", "run", "run a b", "start a", "a run"] {
            let error = job_of(&words(bad)).unwrap_err();
            assert!(matches!(error, Error::Refused(_)), "{bad}");
            assert_eq!(error.message(), "usage: hobnix job run <id>");
        }
        let config = Config::from_env();
        assert!(run(&words("run"), &config).is_err());
    }
}
