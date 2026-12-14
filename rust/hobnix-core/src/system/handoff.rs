//! The hand-off (ADR 0036 SA6, note of 2026-12-13): the one place that replaces this program with another, for the CLI front, which
//! ends by becoming the script the person asked for.
//!
//! It is not the process runner. The runner clears the environment, limits the time and output of a program and waits for it. A
//! hand-off does the opposite on purpose: the environment, the standard streams, the terminal and the process id stay as they are, and
//! the exit code of the new program is the exit code of the command, because nothing of this program is left to wait. Nothing is
//! started beside it, so no program is left unwaited. It is for the front of `hs`, never for an operation of the core or the web.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Replaces this program with `program` (a name looked up in `PATH`, or a path) and `arguments`. It returns only when that could
/// not be done: the program is not there, or the system refused to start it.
pub fn hand_off(config: &Config, program: &str, arguments: &[String]) -> SystemError {
    let Some(found) = config.program(program) else {
        return SystemError::new(
            SystemName::Scripts,
            "hand off to",
            program,
            SystemErrorKind::NotFound,
        );
    };
    let error = Command::new(found.path()).args(arguments).exec();
    let kind = if error.kind() == std::io::ErrorKind::PermissionDenied {
        SystemErrorKind::Refused
    } else {
        SystemErrorKind::NotFound
    };
    SystemError::new(SystemName::Scripts, "hand off to", program, kind).because(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const CHILD: &str = "HOBNIX_HANDOFF_TEST_CHILD";

    /// Runs only in the child process of `the_program_becomes_the_script`: it hands off to a shell that prints a variable it was given
    /// and ends with a code of its own.
    #[test]
    fn child_that_hands_off() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let config = Config::from_env();
        let script = "printf '%s|%s\\n' \"$HANDOFF_MARK\" \"$1\"; exit 7";
        let error = hand_off(
            &config,
            "sh",
            &["-c".into(), script.into(), "sh".into(), "arg".into()],
        );
        panic!("the hand-off returned: {error}");
    }

    #[test]
    fn the_program_becomes_the_script_with_its_environment_and_exit_code() {
        let me = std::env::current_exe().expect("the test program");
        let output = Command::new(me)
            .args([
                "--exact",
                "system::handoff::tests::child_that_hands_off",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HANDOFF_MARK", "kept")
            .output()
            .expect("the child starts");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("kept|arg"), "{text}");
        assert_eq!(output.status.code(), Some(7));
    }

    #[test]
    fn a_program_that_is_not_there_is_not_found_and_this_program_goes_on() {
        let config = Config::from_variables([("PATH", "/nonexistent")]);
        let error = hand_off(&config, "no-such-program-here", &[]);
        assert_eq!(error.kind(), &SystemErrorKind::NotFound);
        assert!(error.to_string().contains("no-such-program-here"));
    }
}
