//! systemd, through `systemctl` and `systemd-run` (ADR 0036 SA9). `is-active` answers with one word of text, which is what is read
//! here; a start or a stop answers with its exit code.

mod unit;

pub use self::unit::{JobUnit, UnitName};
use super::config::{CommandLine, Config};
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

/// How long `systemctl is-active` may take before it is killed.
const IS_ACTIVE_TIME_LIMIT: Duration = Duration::from_secs(20);
/// The answer is one word.
const IS_ACTIVE_OUTPUT_LIMIT: usize = 4096;
/// `systemd-run --no-block` returns once systemd has the unit, without waiting for it to start.
const START_UNIT_TIME_LIMIT: Duration = Duration::from_secs(30);
/// `systemctl stop` waits until the unit is stopped, and systemd gives the unit its own stop time (90 s by default, more when the
/// unit says so) before it kills it: the limit is well above that.
const STOP_TIME_LIMIT: Duration = Duration::from_mins(15);
/// A start or a stop prints a line or two.
const CHANGE_OUTPUT_LIMIT: usize = 64 * 1024;
/// `systemctl stop` of a unit that is not loaded: there is nothing to stop.
const NOT_LOADED: i32 = 5;
/// What `systemctl` and `systemd-run` read from their environment on the way to the system bus.
const SYSTEMCTL_ENVIRONMENT: [&str; 2] = ["DBUS_SYSTEM_BUS_ADDRESS", "SYSTEMD_BUS_TIMEOUT"];
/// What the unit of a job gets from this program's environment when it is set, as `hs_job` (lib/job.sh) hands it to its unit, and
/// where the scripts are: `hs_job` names their folder in the command of its unit instead. Names of paths and switches, never a secret.
const UNIT_ENVIRONMENT: [&str; 7] = [
    "HS_SCRIPTS",
    "HS_JOBS_DIR",
    "HS_ASK_DIR",
    "HS_RUN_DIR",
    "HS_ASK_TIMEOUT",
    "HOBNIX_BIN",
    "HS_JOB_RECORD",
];

/// The service manager.
pub trait Systemd: fmt::Debug + Send + Sync {
    /// Read. True when the unit is active or activating; any other answer, or none, means it is not.
    fn is_unit_active(&self, unit: &str) -> bool;

    /// Change. Starts the transient service `unit.name` that runs this program with `unit.args`, without waiting for it to end
    /// (`systemd-run --no-block`). Only the start has a time limit.
    ///
    /// # Errors
    /// `not-found` without `systemd-run` or this program; `exited` when systemd refused the unit (a unit of that name exists, a bad
    /// property); `time-out`.
    fn start_job_unit(&self, unit: &JobUnit<'_>) -> Result<(), SystemError>;

    /// Change. Stops the unit and waits until systemd has stopped it (`systemctl stop`), up to [`STOP_TIME_LIMIT`].
    ///
    /// # Errors
    /// As [`Systemd::start_job_unit`]; a unit that is not loaded is not an error.
    fn stop_unit(&self, unit: &UnitName) -> Result<(), SystemError>;
}

/// The [`Systemd`] of this machine.
#[derive(Debug)]
pub(crate) struct SystemctlTool {
    /// None when there is no `systemctl` to run: then no unit counts as active.
    command: Option<CommandLine>,
    /// None when there is no `systemd-run`: then no unit starts.
    systemd_run: Option<CommandLine>,
    /// This program, by its absolute path, as the unit of a job runs it.
    hobnix: Option<Program>,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
    /// What the unit of a job gets, `PATH` first; a value that is not UTF-8 cannot be an argument and is left out.
    unit_environment: Vec<(&'static str, String)>,
}

impl SystemctlTool {
    pub(crate) fn new(config: &Config) -> SystemctlTool {
        let fixed = [
            ("HS_LANG", OsStr::new("en")),
            ("PATH", config.search_path()),
        ];
        SystemctlTool {
            command: config.systemctl(),
            systemd_run: config.systemd_run(),
            hobnix: config.hobnix_program(),
            search_path: config.search_path().to_os_string(),
            environment: config
                .named(SYSTEMCTL_ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
            unit_environment: fixed
                .into_iter()
                .chain(config.named(UNIT_ENVIRONMENT))
                .filter_map(|(name, value)| Some((name, value.to_str()?.to_string())))
                .collect(),
        }
    }

    /// Runs `command` with `args` after its own, with the error output kept: what these tools are given and print holds no secret.
    fn run_change(
        &self,
        command: Option<&CommandLine>,
        args: &[&str],
        (action, object): (&'static str, &str),
        time_limit: Duration,
    ) -> Result<Finished, SystemError> {
        let missing = || {
            SystemError::new(
                SystemName::Systemd,
                action,
                object,
                SystemErrorKind::NotFound,
            )
        };
        let command = command.ok_or_else(missing)?;
        let mut all: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        all.extend_from_slice(args);
        let environment = self.call_environment();
        let call = Call {
            program: &command.program,
            args: &all,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::KeptErrors,
            time_limit: Some(time_limit),
            output_limit: CHANGE_OUTPUT_LIMIT,
        };
        process::run(&call, SystemName::Systemd, action, object)
    }

    fn call_environment(&self) -> Vec<(&str, &OsStr)> {
        self.environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect()
    }
}

/// Ok for an exit code in `done`, else `exited` with the first line of the error output, which names what systemd refused.
fn ended(
    finished: &Finished,
    done: &[i32],
    (action, object): (&'static str, &str),
) -> Result<(), SystemError> {
    match finished.code {
        Some(code) if done.contains(&code) => Ok(()),
        code => Err(SystemError::new(
            SystemName::Systemd,
            action,
            object,
            SystemErrorKind::Exited(code),
        )
        .with_detail(&String::from_utf8_lossy(&finished.stderr))),
    }
}

impl Systemd for SystemctlTool {
    fn is_unit_active(&self, unit: &str) -> bool {
        let Some(command) = self.command.as_ref().filter(|_| !unit.is_empty()) else {
            return false;
        };
        let mut args: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        args.extend(["is-active", unit]);
        let environment = self.call_environment();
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

    fn start_job_unit(&self, unit: &JobUnit<'_>) -> Result<(), SystemError> {
        let named = ("start", unit.name().as_str());
        let hobnix = self
            .hobnix
            .as_ref()
            .and_then(|program| program.path().to_str())
            .ok_or_else(|| {
                SystemError::new(
                    SystemName::Systemd,
                    named.0,
                    "hobnix",
                    SystemErrorKind::NotFound,
                )
            })?;
        let words = unit::systemd_run_arguments(unit, hobnix, &self.unit_environment);
        let args: Vec<&str> = words.iter().map(String::as_str).collect();
        let finished = self.run_change(
            self.systemd_run.as_ref(),
            &args,
            named,
            START_UNIT_TIME_LIMIT,
        )?;
        ended(&finished, &[0], named)
    }

    fn stop_unit(&self, unit: &UnitName) -> Result<(), SystemError> {
        let named = ("stop", unit.as_str());
        let finished = self.run_change(
            self.command.as_ref(),
            &["stop", "--", unit.as_str()],
            named,
            STOP_TIME_LIMIT,
        )?;
        ended(&finished, &[0, NOT_LOADED], named)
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

    const JOB: &str = "20261203-120000-test-abcd";
    const DESCRIPTION: &str = "a test job of the job runner, started as a systemd unit";

    /// `systemd-run` played by `sh`, which gets the arguments of the start as `$0`, `$1` ...
    fn systemd_run_played_by(script: &str) -> SystemctlTool {
        SystemctlTool::new(&Config::from_variables([
            ("PATH", "/usr/bin:/bin".to_string()),
            ("HS_SYSTEMD_RUN", format!("sh -c '{script}'")),
            ("HOBNIX_BIN", "/opt/hobnix/bin/hobnix".to_string()),
        ]))
    }

    fn start(tool: &SystemctlTool) -> Result<(), SystemError> {
        let name = UnitName::for_job(JOB).expect("a job id");
        let unit = JobUnit::new(&name, DESCRIPTION, &["job", "run", JOB]).expect("a unit");
        tool.start_job_unit(&unit)
    }

    #[test]
    fn the_unit_runs_hobnix_job_run() {
        let folder = crate::db::tests::TempDir::new("systemd-run");
        let log = folder.0.join("arguments");
        let script = format!("printf \"%s\\n\" \"$0\" \"$@\" > \"{}\"", log.display());
        start(&systemd_run_played_by(&script)).expect("started");
        let written = std::fs::read_to_string(&log).expect("the arguments");
        let unit = format!("hs-job-{JOB}");
        let expected = [
            format!("--unit={unit}"),
            format!("--description={DESCRIPTION}"),
            "--no-block".to_string(),
            "--collect".to_string(),
            "--property=Type=exec".to_string(),
            format!("--setenv=HS_JOB_ID={JOB}"),
            format!("--setenv=HS_JOB_UNIT={unit}"),
            "--setenv=HS_CALLER=job".to_string(),
            "--setenv=HS_LANG=en".to_string(),
            "--setenv=PATH=/usr/bin:/bin".to_string(),
            "--setenv=HOBNIX_BIN=/opt/hobnix/bin/hobnix".to_string(),
            "--".to_string(),
            "/opt/hobnix/bin/hobnix".to_string(),
            "job".to_string(),
            "run".to_string(),
            JOB.to_string(),
        ];
        assert_eq!(written.lines().collect::<Vec<_>>(), expected);
        assert!(
            written
                .lines()
                .all(|arg| arg.len() <= DESCRIPTION.len() + 16)
        );
    }

    #[test]
    fn a_refused_start_is_an_error_with_the_code() {
        let error =
            start(&systemd_run_played_by("echo unit exists >&2; exit 1")).expect_err("refused");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
        assert!(error.to_string().contains("unit exists"), "{error}");
        let none = SystemctlTool::new(&Config::from_variables([("PATH", "/nonexistent")]));
        let missing = start(&none).expect_err("no systemd-run");
        assert_eq!(*missing.kind(), SystemErrorKind::NotFound);
    }

    #[test]
    fn stop_waits_and_not_loaded_is_done() {
        let unit = UnitName::for_job(JOB).expect("a job id");
        let expected = format!("stop -- hs-job-{JOB}");
        let tool = played_by(&format!("test \"$0 $1 $2\" = \"{expected}\" || exit 9"));
        assert!(tool.stop_unit(&unit).is_ok());
        assert!(played_by("exit 5").stop_unit(&unit).is_ok());
        let error = played_by("exit 1").stop_unit(&unit).expect_err("failed");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
    }
}
