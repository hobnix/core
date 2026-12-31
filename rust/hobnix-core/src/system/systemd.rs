//! systemd, through `systemctl`, `systemd-run` and `busctl` (ADR 0036 SA9). `is-active` answers with one word of text, which is what
//! is read here; a start or a stop answers with its exit code. `busctl monitor --json=short` prints each signal as one line of JSON,
//! which the caller reads (the unit watcher of `hobnixd`).

mod credentials;
mod state;
mod unit;

use self::credentials::StagedCredentials;
pub use self::state::{ActiveState, UnitState};
pub(crate) use self::unit::is_credential_name;
pub use self::unit::{JobUnit, UnitCredential, UnitName};
use super::config::{CommandLine, Config};
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::follow::{Follower, LineFollower, Watch};
use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// How long a read (`systemctl is-active`, `systemctl show`) may take before it is killed.
const READ_TIME_LIMIT: Duration = Duration::from_secs(20);
/// The answer is one word.
const IS_ACTIVE_OUTPUT_LIMIT: usize = 4096;
/// At most this many units are asked for in one `systemctl show`.
const UNIT_STATES_PER_CALL: usize = 200;
/// Five short lines per unit.
const UNIT_STATES_OUTPUT_LIMIT: usize = 1 << 20;
/// `systemd-run --no-block` returns once systemd has the unit, without waiting for it to start; without `--no-block` (a unit with
/// credentials) it returns once the unit has started its program.
const START_UNIT_TIME_LIMIT: Duration = Duration::from_secs(30);
/// `systemctl stop` waits until the unit is stopped, and systemd gives the unit its own stop time (90 s by default, more when the
/// unit says so) before it kills it: the limit is well above that.
const STOP_TIME_LIMIT: Duration = Duration::from_mins(15);
/// A start or a stop prints a line or two.
const CHANGE_OUTPUT_LIMIT: usize = 64 * 1024;
/// `systemctl stop` of a unit that is not loaded: there is nothing to stop.
const NOT_LOADED: i32 = 5;
/// The signals [`Systemd::follow_units`] asks the bus for: a changed property of a unit object.
const UNIT_SIGNALS: &str = "--match=type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path_namespace='/org/freedesktop/systemd1/unit'";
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

/// What a start of a job unit left behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartReport {
    /// The staged password files that could not be removed after a good start (paths only); the unit was started all the same.
    pub leftover: Vec<PathBuf>,
}

/// The service manager.
pub trait Systemd: fmt::Debug + Send + Sync {
    /// Read. True when the unit is active or activating; any other answer, or none, means it is not.
    fn is_unit_active(&self, unit: &str) -> bool {
        self.unit_activity(unit).unwrap_or(false)
    }

    /// Read. True when the unit is active or activating, false for any other answer of systemd; an empty name is not active.
    ///
    /// # Errors
    /// When systemd gives no answer: no `systemctl`, it cannot run, it takes too long, or its answer is cut off. A caller that must
    /// never end a job that might run counts that as active.
    fn unit_activity(&self, unit: &str) -> Result<bool, SystemError>;

    /// Read. The state of each of `units` (`systemctl show`, one call per 200 units). A unit systemd gives no
    /// block for is missing from the answer: its state is unknown, which a caller counts as alive.
    ///
    /// # Errors
    /// When systemd gives no answer: no `systemctl`, it cannot run, it fails, it takes longer than 20 s, or its answer is cut off.
    fn unit_states(&self, units: &[&str]) -> Result<Vec<UnitState>, SystemError>;

    /// Change. Starts the transient service `unit.name` that runs this program with `unit.args`, without waiting for it to end
    /// (`systemd-run --no-block`). Only the start has a time limit.
    ///
    /// A unit with credentials (ADR 0038 JR16) gets each from a file of mode 0600 in the password folder (`HS_CREDENTIAL_DIR`,
    /// `/run/hs/credentials` by default) through `LoadCredential=`; it is started without `--no-block`, so that systemd has copied
    /// the files when `systemd-run` returns, and the files are removed then, whatever the result.
    ///
    /// When the unit fails, systemd starts `hs-notify-failure@<unit>.service`, which pushes a message (ADR 0038 JR23); a clean end
    /// and a stop by SIGTERM do not.
    ///
    /// # Errors
    /// `not-found` without `systemd-run` or this program; `exited` when systemd refused the unit (a unit of that name exists, a bad
    /// property); `time-out`; `refused` when a password file cannot be written. A staged file that cannot be removed after a failed
    /// start is named in the error, by its path.
    fn start_job_unit(&self, unit: &JobUnit<'_>) -> Result<StartReport, SystemError>;

    /// Change. Stops the unit and waits until systemd has stopped it (`systemctl stop`), up to 15 minutes.
    ///
    /// # Errors
    /// As [`Systemd::start_job_unit`]; a unit that is not loaded is not an error.
    fn stop_unit(&self, unit: &UnitName) -> Result<(), SystemError>;

    /// Change. Asks systemd to restart the unit and does not wait for it (`systemctl restart --no-block`).
    ///
    /// # Errors
    /// As [`Systemd::start_job_unit`].
    fn restart_unit(&self, unit: &UnitName) -> Result<(), SystemError>;

    /// Read. Follows the changed properties of every unit: `busctl --system monitor --json=short`, one line of JSON per signal of an
    /// object under `/org/freedesktop/systemd1/unit` (ADR 0036 SA7). No time limit; dropping the handle stops `busctl`.
    ///
    /// # Errors
    /// `not-found` without `busctl` or when it cannot start.
    fn follow_units(&self) -> Result<Box<dyn LineFollower>, SystemError>;
}

/// The [`Systemd`] of this machine.
#[derive(Debug)]
pub(crate) struct SystemctlTool {
    /// None when there is no `systemctl` to run: then no unit counts as active.
    command: Option<CommandLine>,
    /// None when there is no `systemd-run`: then no unit starts.
    systemd_run: Option<CommandLine>,
    /// None when there is no `busctl`: then no unit is followed.
    busctl: Option<CommandLine>,
    /// This program, by its absolute path, as the unit of a job runs it.
    hobnix: Option<Program>,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
    /// What the unit of a job gets, `PATH` first; a value that is not UTF-8 cannot be an argument and is left out.
    unit_environment: Vec<(&'static str, String)>,
    /// Where the passwords of a unit are staged.
    credential_folder: String,
    start_time_limit: Duration,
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
            busctl: config.busctl(),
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
            credential_folder: config.credential_folder().to_string(),
            start_time_limit: START_UNIT_TIME_LIMIT,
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
            run_as: None,
        };
        process::run(&call, SystemName::Systemd, action, object)
    }

    /// Runs `systemctl` with `args` after its own, as a read: no input, no error output, 20 s; an answer longer than `output_limit`
    /// is no answer.
    fn run_read(
        &self,
        args: &[&str],
        (action, object): (&'static str, &str),
        output_limit: usize,
    ) -> Result<Finished, SystemError> {
        let failed = |kind| SystemError::new(SystemName::Systemd, action, object, kind);
        let command = self
            .command
            .as_ref()
            .ok_or_else(|| failed(SystemErrorKind::NotFound))?;
        let mut all: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        all.extend_from_slice(args);
        let environment = self.call_environment();
        let call = Call {
            program: &command.program,
            args: &all,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(READ_TIME_LIMIT),
            output_limit,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Systemd, action, object)?;
        if finished.is_stdout_cut {
            return Err(failed(SystemErrorKind::Unparsable));
        }
        Ok(finished)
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
    fn unit_activity(&self, unit: &str) -> Result<bool, SystemError> {
        if unit.is_empty() {
            return Ok(false);
        }
        // the exit status does not count: `is-active` ends with 3 for a unit that is activating
        let finished = self.run_read(
            &["is-active", unit],
            ("is-active", unit),
            IS_ACTIVE_OUTPUT_LIMIT,
        )?;
        Ok(matches!(
            String::from_utf8_lossy(&finished.stdout).trim(),
            "active" | "activating"
        ))
    }

    fn unit_states(&self, units: &[&str]) -> Result<Vec<UnitState>, SystemError> {
        let mut states = Vec::new();
        for chunk in units.chunks(UNIT_STATES_PER_CALL) {
            let mut args = vec!["show"];
            args.extend(state::PROPERTIES);
            args.push("--");
            args.extend_from_slice(chunk);
            let named = ("show", chunk.first().copied().unwrap_or_default());
            let finished = self.run_read(&args, named, UNIT_STATES_OUTPUT_LIMIT)?;
            // `show` answers 0 for a unit that is not loaded too; anything else is no answer
            if finished.code != Some(0) {
                return Err(SystemError::new(
                    SystemName::Systemd,
                    named.0,
                    named.1,
                    SystemErrorKind::Exited(finished.code),
                ));
            }
            let output = String::from_utf8_lossy(&finished.stdout);
            states.extend(state::parse_states(&output, chunk));
        }
        Ok(states)
    }

    fn start_job_unit(&self, unit: &JobUnit<'_>) -> Result<StartReport, SystemError> {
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
        let staged =
            StagedCredentials::stage(&self.credential_folder, unit.name(), unit.credentials())?;
        let words =
            unit::systemd_run_arguments(unit, &staged.files(), hobnix, &self.unit_environment);
        let args: Vec<&str> = words.iter().map(String::as_str).collect();
        let started = self
            .run_change(
                self.systemd_run.as_ref(),
                &args,
                named,
                self.start_time_limit,
            )
            .and_then(|finished| ended(&finished, &[0], named));
        // systemd has its copies now, or the start failed: the originals go either way (JR16)
        let leftover = staged.remove();
        match started {
            Ok(()) => Ok(StartReport { leftover }),
            Err(error) if leftover.is_empty() => Err(error),
            Err(error) => Err(error.with_leftover(&leftover)),
        }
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

    fn restart_unit(&self, unit: &UnitName) -> Result<(), SystemError> {
        let named = ("restart", unit.as_str());
        let finished = self.run_change(
            self.command.as_ref(),
            &["restart", "--no-block", "--", unit.as_str()],
            named,
            self.start_time_limit,
        )?;
        ended(&finished, &[0], named)
    }

    fn follow_units(&self) -> Result<Box<dyn LineFollower>, SystemError> {
        let (action, object) = ("monitor", "units");
        let command = self.busctl.as_ref().ok_or_else(|| {
            SystemError::new(
                SystemName::Systemd,
                action,
                object,
                SystemErrorKind::NotFound,
            )
        })?;
        let mut args: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        args.extend(["--system", "monitor", "--json=short", UNIT_SIGNALS]);
        let environment = self.call_environment();
        let follower = Follower::start(&Watch {
            program: &command.program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            system: SystemName::Systemd,
            action,
            object,
            in_group: false,
            errors: Stderr::Dropped,
        })?;
        Ok(Box::new(follower))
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

    #[test]
    fn unit_states_asks_once_and_reads_the_blocks() {
        let script = "test \"$0 $1 $2 ${11} ${12} ${13}\" = \"show -p Id -- hs-job-a hs-job-b\" || exit 9; \
                      printf \"Id=hs-job-a.service\\nLoadState=loaded\\nActiveState=failed\\nExecMainStatus=2\\n\"";
        let states = played_by(script)
            .unit_states(&["hs-job-a", "hs-job-b"])
            .expect("an answer");
        assert_eq!(
            states,
            [UnitState {
                name: "hs-job-a".to_string(),
                active: ActiveState::Failed,
                result: None,
                main_status: Some(2),
            }]
        );
        let asked_none = played_by("exit 9").unit_states(&[]).expect("no call");
        assert!(asked_none.is_empty());
        let error = played_by("exit 1")
            .unit_states(&["hs-job-a"])
            .expect_err("no answer");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
        let none = SystemctlTool::new(&Config::from_variables([("PATH", "/nonexistent")]));
        let missing = none.unit_states(&["hs-job-a"]).expect_err("no systemctl");
        assert_eq!(*missing.kind(), SystemErrorKind::NotFound);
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

    fn start(tool: &SystemctlTool) -> Result<StartReport, SystemError> {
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
            format!("--property=OnFailure=hs-notify-failure@{unit}.service"),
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
        // the failure push argument (79 bytes) is the longest; still no room for a hidden payload
        assert!(
            written
                .lines()
                .all(|arg| arg.len() <= DESCRIPTION.len() + 32)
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

    const PASSWORD: &str = "hunter2-test-password";

    /// `systemd-run` played by `sh` on the search path of the tests (the script uses `cat` and `stat`), with the password folder
    /// `credentials` in the folder of the test. The script finds the staged file in `$p`.
    fn systemd_run_with_passwords(
        script: &str,
        name: &str,
    ) -> (SystemctlTool, crate::db::tests::TempDir, PathBuf) {
        let folder = crate::db::tests::TempDir::new(name);
        let credentials = folder.0.join("credentials");
        let find = "for a in \"$0\" \"$@\"; do case \"$a\" in --property=LoadCredential=*) p=\"${a#*:}\";; esac; done";
        let tool = SystemctlTool::new(&Config::from_variables([
            ("PATH", std::env::var("PATH").expect("PATH")),
            ("HS_SYSTEMD_RUN", format!("sh -c '{find}; {script}'")),
            ("HOBNIX_BIN", "/opt/hobnix/bin/hobnix".to_string()),
            ("HS_CREDENTIAL_DIR", credentials.display().to_string()),
        ]));
        (tool, folder, credentials)
    }

    fn start_with_password(tool: &SystemctlTool) -> Result<StartReport, SystemError> {
        let name = UnitName::for_job(JOB).expect("a job id");
        let secret = crate::Secret::new(PASSWORD);
        let credentials = [UnitCredential {
            name: "pw",
            secret: &secret,
        }];
        let unit = JobUnit::new(&name, DESCRIPTION, &["job", "run", JOB])
            .and_then(|unit| unit.with_credentials(&credentials))
            .expect("a unit");
        tool.start_job_unit(&unit)
    }

    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).expect("written by the script")
    }

    #[test]
    fn a_password_never_reaches_argv_or_the_environment() {
        let script = "printf \"%s\\n\" \"$0\" \"$@\" > \"$p.args\"; export -p > \"$p.env\"; cat \"$p\" > \"$p.copy\"";
        let (tool, _folder, credentials) = systemd_run_with_passwords(script, "systemd-run-argv");
        start_with_password(&tool).expect("started");
        let staged = credentials.join(format!("hs-job-{JOB}.pw"));
        let with = |suffix: &str| PathBuf::from(format!("{}.{suffix}", staged.display()));
        assert_eq!(read(&with("copy")), PASSWORD);
        let arguments = read(&with("args"));
        let environment = read(&with("env"));
        for text in [&arguments, &environment] {
            assert!(!text.contains(PASSWORD), "{text}");
        }
        let load = format!("--property=LoadCredential=pw:{}", staged.display());
        assert!(arguments.lines().any(|line| line == load), "{arguments}");
        assert!(!arguments.lines().any(|line| line == "--no-block"));
    }

    #[test]
    fn the_staged_file_is_0600_and_gone_after_a_good_start() {
        let script = "stat -c %a \"$p\" > \"$p.mode\"";
        let (tool, _folder, credentials) = systemd_run_with_passwords(script, "systemd-run-good");
        let report = start_with_password(&tool).expect("started");
        assert_eq!(report, StartReport::default());
        let staged = credentials.join(format!("hs-job-{JOB}.pw"));
        let seen = PathBuf::from(format!("{}.mode", staged.display()));
        assert_eq!(read(&seen).trim(), "600");
        assert!(!staged.exists());
        assert_eq!(mode(&credentials), 0o700);
    }

    #[test]
    fn the_staged_file_is_gone_after_a_failed_start() {
        let script = "test -f \"$p\" || exit 9; echo unit exists >&2; exit 1";
        let (tool, _folder, credentials) = systemd_run_with_passwords(script, "systemd-run-failed");
        let error = start_with_password(&tool).expect_err("refused");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
        assert!(!error.to_string().contains(PASSWORD));
        assert!(!credentials.join(format!("hs-job-{JOB}.pw")).exists());
    }

    #[test]
    fn the_staged_file_is_gone_after_a_start_that_timed_out() {
        let (mut tool, _folder, credentials) =
            systemd_run_with_passwords("sleep 5", "systemd-run-timed-out");
        tool.start_time_limit = Duration::from_secs(1);
        let error = start_with_password(&tool).expect_err("too slow");
        assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
        assert!(!credentials.join(format!("hs-job-{JOB}.pw")).exists());
    }

    #[test]
    fn a_staged_file_that_exists_is_not_overwritten() {
        let script = "printf x > \"$p.started\"";
        let (tool, _folder, credentials) = systemd_run_with_passwords(script, "systemd-run-exists");
        std::fs::create_dir_all(&credentials).expect("the folder");
        let staged = credentials.join(format!("hs-job-{JOB}.pw"));
        std::fs::write(&staged, "old").expect("written");
        let error = start_with_password(&tool).expect_err("exists");
        assert_eq!(*error.kind(), SystemErrorKind::Refused);
        assert_eq!(read(&staged), "old");
        assert!(!PathBuf::from(format!("{}.started", staged.display())).exists());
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

    #[test]
    fn follow_units_runs_busctl_monitor_and_yields_its_lines() {
        let path = std::env::var("PATH").expect("PATH");
        let expected = format!("--system monitor --json=short {UNIT_SIGNALS}");
        let script = format!("test \"$0 $1 $2 $3\" = \"{expected}\" || exit 9; echo line");
        let tool = SystemctlTool::new(&Config::from_variables([
            ("PATH", path),
            (
                "HS_BUSCTL",
                format!("sh -c '{}'", script.replace('\'', "'\\''")),
            ),
        ]));
        let mut follower = tool.follow_units().expect("started");
        let wait = Duration::from_secs(5);
        assert_eq!(
            follower.next_line(wait),
            crate::system::Followed::Line("line".into())
        );
        assert_eq!(follower.next_line(wait), crate::system::Followed::Ended);
        let none = SystemctlTool::new(&Config::from_variables([(
            "HS_BUSCTL",
            "/nonexistent/program",
        )]));
        let error = none.follow_units().expect_err("no busctl");
        assert_eq!(*error.kind(), SystemErrorKind::NotFound);
    }

    /// The rule is the `MATCH` of scripts/unit-watch.py, read from beside the source (pkgs/hobnix.nix puts it there in the check
    /// phase), so both watchers ask the bus for the same signals.
    #[test]
    fn the_unit_signals_are_the_match_of_unit_watch_py() {
        let path = format!("{}/../../scripts/unit-watch.py", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).expect("scripts/unit-watch.py");
        let python = text
            .lines()
            .find_map(|line| line.strip_prefix("MATCH = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("a MATCH line");
        assert!(
            !UNIT_SIGNALS.contains(char::is_whitespace),
            "{UNIT_SIGNALS}"
        );
        assert_eq!(UNIT_SIGNALS, format!("--match={python}"));
    }
}
