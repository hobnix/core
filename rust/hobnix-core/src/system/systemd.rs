//! systemd, through `systemctl` (ADR 0036 SA9). `is-active` answers with one word of text, which is what is read here.

use super::config::{CommandLine, Config};
use super::error::SystemName;
use super::process::{self, Call, Stderr, Stdin, Streams};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

/// How long `systemctl is-active` may take before it is killed.
const IS_ACTIVE_TIME_LIMIT: Duration = Duration::from_secs(20);
/// The answer is one word.
const IS_ACTIVE_OUTPUT_LIMIT: usize = 4096;
/// What `systemctl` reads from its environment on the way to the system bus.
const SYSTEMCTL_ENVIRONMENT: [&str; 2] = ["DBUS_SYSTEM_BUS_ADDRESS", "SYSTEMD_BUS_TIMEOUT"];

/// The service manager.
pub trait Systemd: fmt::Debug + Send + Sync {
    /// Read. True when the unit is active or activating; any other answer, or none, means it is not.
    fn is_unit_active(&self, unit: &str) -> bool;
}

/// The [`Systemd`] of this machine.
#[derive(Debug)]
pub(crate) struct SystemctlTool {
    /// None when there is no `systemctl` to run: then no unit counts as active.
    command: Option<CommandLine>,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
}

impl SystemctlTool {
    pub(crate) fn new(config: &Config) -> SystemctlTool {
        SystemctlTool {
            command: config.systemctl(),
            search_path: config.search_path().to_os_string(),
            environment: config
                .named(SYSTEMCTL_ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
        }
    }
}

impl Systemd for SystemctlTool {
    fn is_unit_active(&self, unit: &str) -> bool {
        let Some(command) = self.command.as_ref().filter(|_| !unit.is_empty()) else {
            return false;
        };
        let mut args: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        args.extend(["is-active", unit]);
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program: &command.program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(IS_ACTIVE_TIME_LIMIT),
            output_limit: IS_ACTIVE_OUTPUT_LIMIT,
        };
        // the exit status does not count: `is-active` ends with 3 for a unit that is activating
        process::run(&call, SystemName::Systemd, "is-active", unit).is_ok_and(|finished| {
            !finished.is_stdout_cut
                && matches!(
                    String::from_utf8_lossy(&finished.stdout).trim(),
                    "active" | "activating"
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `systemctl` played by `sh`, which gets `is-active <unit>` as `$0` and `$1`.
    fn played_by(script: &str) -> SystemctlTool {
        let path = std::env::var("PATH").expect("PATH");
        let command = format!("sh -c '{script}'");
        SystemctlTool::new(&Config::from_variables([
            ("PATH", path),
            ("HS_SYSTEMCTL", command),
        ]))
    }

    #[test]
    fn the_word_counts_whatever_the_exit_status_is() {
        let tool = played_by("test \"$0 $1\" = \"is-active u\" && echo activating; exit 3");
        assert!(tool.is_unit_active("u"));
        assert!(played_by("echo active").is_unit_active("u"));
        assert!(!played_by("echo inactive; exit 3").is_unit_active("u"));
        assert!(!played_by("exit 0").is_unit_active("u"));
    }

    #[test]
    fn no_unit_and_no_systemctl_mean_not_active() {
        assert!(!played_by("echo active").is_unit_active(""));
        let none = SystemctlTool::new(&Config::from_variables([(
            "HS_SYSTEMCTL",
            "/nonexistent/program",
        )]));
        assert!(!none.is_unit_active("u"));
    }
}
