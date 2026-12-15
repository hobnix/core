//! The programs the sign-in asks (#1430 step 4): `ntlm_auth`, `unix_chkpwd` and `chpasswd` read a password on their input, `wbinfo`
//! reads nothing. A password reaches them on the input only, never in an argument or a variable (ADR 0036 SA6); their error output is
//! dropped, because it could repeat what they read.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use crate::Secret;
use std::time::Duration;

/// How many bytes of a helper's output are kept (64 KiB); the rest is read and dropped.
pub const HELPER_OUTPUT_LIMIT: usize = 64 << 10;

/// What a helper answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperOutput {
    /// The exit code; None when a signal ended the helper.
    pub code: Option<i32>,
    /// The standard output, at most [`HELPER_OUTPUT_LIMIT`] bytes.
    pub stdout: Vec<u8>,
}

/// Runs `program` (a path, or a name looked up in the `PATH` of `config`) with the fixed `args`, writes `stdin` to its input and
/// closes it (nothing when None), and waits at most `time_limit`; past it the helper is killed.
///
/// # Errors
/// A [`SystemError`] of [`SystemName::Helper`] when the program is not there, cannot start, ends past its time limit or did not read
/// all of its input.
pub fn run_with_stdin(
    config: &Config,
    program: &str,
    args: &[&str],
    stdin: Option<&Secret>,
    time_limit: Duration,
) -> Result<HelperOutput, SystemError> {
    let Some(found) = config.program(program) else {
        return Err(SystemError::new(
            SystemName::Helper,
            "run",
            program,
            SystemErrorKind::NotFound,
        ));
    };
    let call = Call {
        program: &found,
        args,
        search_path: config.search_path(),
        env: &[],
        streams: Streams::Unkept {
            stdin: stdin.map_or(Stdin::Closed, Stdin::Secret),
            stderr: Stderr::Dropped,
        },
        time_limit: Some(time_limit),
        output_limit: HELPER_OUTPUT_LIMIT,
        run_as: None,
    };
    let finished = process::run(&call, SystemName::Helper, "run", program)?;
    Ok(HelperOutput {
        code: finished.code,
        stdout: finished.stdout,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config::from_variables([("PATH", std::env::var_os("PATH").expect("PATH"))])
    }

    #[test]
    fn the_input_reaches_the_helper_and_its_output_comes_back() {
        let secret = Secret::new("pass word\n");
        let output = run_with_stdin(&config(), "cat", &[], Some(&secret), Duration::from_secs(5));
        assert_eq!(
            output.ok(),
            Some(HelperOutput {
                code: Some(0),
                stdout: b"pass word\n".to_vec(),
            })
        );
    }

    #[test]
    fn without_input_the_helper_reads_an_end_of_file() {
        let output = run_with_stdin(&config(), "cat", &[], None, Duration::from_secs(5));
        assert_eq!(output.map(|output| output.stdout).ok(), Some(Vec::new()));
    }

    #[test]
    fn a_helper_past_its_time_limit_is_an_error() {
        let output = run_with_stdin(&config(), "sleep", &["5"], None, Duration::from_millis(100));
        assert!(output.is_err());
    }

    #[test]
    fn a_missing_helper_is_not_found() {
        let output = run_with_stdin(
            &config(),
            "no-such-helper-hobnix",
            &[],
            None,
            Duration::from_secs(1),
        );
        assert!(output.is_err());
    }
}
