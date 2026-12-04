//! The bash scripts the core still calls while they exist (ADR 0036 SA2). Their answers are lines of text. A script can read and
//! write secrets, so no error takes in anything a script read or wrote (SA8).

mod environment;

use self::environment::{Caller, Environment};
use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use crate::locks::InstanceName;
use crate::{Error, Result, Secret};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

const VAULT_USAGE_TIME_LIMIT: Duration = Duration::from_secs(30);
/// The pairing: remote.sh makes a login or mounts a share.
const REMOTE_TIME_LIMIT: Duration = Duration::from_mins(10);
/// `hs_job` returns once the job record is written and `systemd-run` has taken the job.
const START_JOB_TIME_LIMIT: Duration = Duration::from_mins(1);
/// The writer of the event log waits up to 30 s for a busy database.
const EMIT_EVENT_TIME_LIMIT: Duration = Duration::from_mins(1);
/// live.sh only counts the topics up in the state database, which may be busy as for an event.
const REFRESH_LIVE_TIME_LIMIT: Duration = Duration::from_mins(1);
/// notify.sh sends at once or holds the message for the quiet hours; a provider that does not answer is cut off here.
const NOTIFY_TIME_LIMIT: Duration = Duration::from_mins(1);
/// manage-ct.sh asks Incus twice and lists the processes inside the instance.
const INSTANCE_USERS_TIME_LIMIT: Duration = Duration::from_secs(30);
/// How much of the answer of a script is kept; a longer one counts as no answer.
const OUTPUT_LIMIT: usize = 1 << 20;

/// A background job: what `hs_job` gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSpec {
    /// The short name that the unit and the record are named after.
    pub slug: String,
    /// What the job does, as the job list shows it.
    pub description: String,
    /// The command to run, program first. Names only: no secret goes into an argument.
    pub argv: Vec<String>,
}

/// The bash scripts.
pub trait Scripts: fmt::Debug + Send + Sync {
    /// Read. What `vault.sh usage` prints, whatever its exit status; "" when it cannot run or does not end in time.
    fn vault_usage(&self) -> String;

    /// Change. Starts the job through `hs_job` (lib/job-start.sh), with the input and the error output of this process; the name of
    /// the unit. Only the start has a time limit; systemd runs the job itself, without this program.
    ///
    /// # Errors
    /// `Failed` when the job cannot be started or the start does not end in time. At the time-out the shell that ran `hs_job` is
    /// stopped with what it started; the job may still have been recorded, or handed to systemd, which then runs it.
    fn start_job(&self, job: &JobSpec) -> Result<String>;

    /// Change. remote.sh with `args` (names only, never a secret) and `stdin`: the exit code (-1 after a signal) and what it
    /// printed. None when it cannot run or does not end in time; then it is stopped with what it started, in the middle of its
    /// work.
    fn remote(&self, args: &[&str], stdin: Option<&Secret>) -> Option<(i32, String)>;

    /// Change. Writes one event through `event_emit` of lib/event.sh (lib/event-emit.sh), which is best effort and ends with
    /// success also when it wrote nothing.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn emit_event(
        &self,
        kind: &str,
        subject: &str,
        level: &str,
        payload: &str,
    ) -> std::result::Result<(), SystemError>;

    /// Change. Has the live state read again after a change of `resources` (`live.sh refresh <kind>:<name>...`): the state
    /// database counts up the topics that lib/event-topics.tsv lists for the row `resource.<kind>`. No resource, a kind without a
    /// row or a name that is no instance name asks for every topic (`--all`, as `hs_job` does).
    /// The last two are also an error (`Refused`, naming only the kinds) after the refresh, so the caller logs it once.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed; `Refused` after a refresh of every topic for a
    /// resource that could not be named (see above).
    fn refresh_live(&self, resources: &[String]) -> std::result::Result<(), SystemError>;

    /// Change. Sends one push through notify.sh (`--category <category> <title> <message>`, the category's priority), which holds it in
    /// the quiet hours. The texts are descriptions, never a secret (SA6), and are never translated.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn notify(
        &self,
        category: &str,
        title: &str,
        message: &str,
    ) -> std::result::Result<(), SystemError>;

    /// Read. The services that run in the instance `name`, in the order of `manage-ct.sh <name> --users` (the first field of each
    /// line): what goes down with a stop.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time, does not succeed or answers more than can be read.
    fn instance_users(&self, name: &InstanceName) -> std::result::Result<Vec<String>, SystemError>;
}

/// The scripts of this installation, run with bash.
#[derive(Debug)]
pub(crate) struct BashScripts {
    bash: Option<Program>,
    search_path: OsString,
    /// None when `HS_SCRIPTS` names no folder: then no script runs.
    folder: Option<String>,
    vault: Option<String>,
    remote: Option<String>,
    vault_environment: Environment,
    job_environment: Environment,
    remote_environment: Environment,
    event_environment: Environment,
    live_environment: Environment,
    instance_environment: Environment,
    notify_environment: Environment,
    /// [`START_JOB_TIME_LIMIT`]; a field so that a test does not have to wait that long.
    start_job_time_limit: Duration,
}

/// One run of one script.
#[derive(Debug)]
struct Run<'a> {
    action: &'static str,
    /// None when the folder of the scripts is not known.
    script: Option<&'a str>,
    args: &'a [&'a str],
    environment: &'a Environment,
    streams: Streams<'a>,
    time_limit: Option<Duration>,
}

impl BashScripts {
    pub(crate) fn new(config: &Config) -> BashScripts {
        let environment = |lists, caller| Environment::of(config, lists, caller);
        BashScripts {
            bash: config.program("bash"),
            search_path: config.search_path().to_os_string(),
            folder: config.scripts_folder().map(str::to_string),
            vault: config.vault_script(),
            remote: config.remote_script(),
            vault_environment: environment(environment::VAULT_USAGE, Caller::OrUi),
            job_environment: environment(environment::START_JOB, Caller::OrUi),
            remote_environment: environment(environment::REMOTE_SCRIPT, Caller::AsGiven),
            event_environment: environment(environment::EMIT_EVENT, Caller::AsGiven),
            live_environment: environment(environment::REFRESH_LIVE, Caller::AsGiven),
            instance_environment: environment(environment::MANAGE_CT_USERS, Caller::AsGiven),
            notify_environment: environment(environment::NOTIFY_SCRIPT, Caller::AsGiven),
            start_job_time_limit: START_JOB_TIME_LIMIT,
        }
    }

    /// A file under the folder of the scripts.
    fn in_folder(&self, file: &str) -> Option<String> {
        self.folder
            .as_ref()
            .map(|folder| format!("{folder}/{file}"))
    }

    fn run(&self, run: Run<'_>) -> std::result::Result<Finished, SystemError> {
        let missing = |object| {
            SystemError::new(
                SystemName::Scripts,
                run.action,
                object,
                SystemErrorKind::NotFound,
            )
        };
        let script = run.script.ok_or_else(|| missing("HS_SCRIPTS"))?;
        let bash = self.bash.as_ref().ok_or_else(|| missing("bash"))?;
        let mut args = vec![script];
        args.extend_from_slice(run.args);
        let environment: Vec<(&str, &OsStr)> = run
            .environment
            .variables
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program: bash,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            streams: run.streams,
            time_limit: run.time_limit,
            output_limit: OUTPUT_LIMIT,
        };
        process::run(&call, SystemName::Scripts, run.action, script)
    }

    /// The name of the unit of the started job.
    fn started_unit(&self, job: &JobSpec) -> std::result::Result<String, SystemError> {
        const ACTION: &str = "start the job";
        let script = self.in_folder("lib/job-start.sh");
        let mut args = vec![job.slug.as_str(), job.description.as_str(), "--"];
        args.extend(job.argv.iter().map(String::as_str));
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &args,
            environment: &self.job_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Terminal,
                stderr: Stderr::Terminal,
            },
            time_limit: Some(self.start_job_time_limit),
        })?;
        let failure = |kind| SystemError::new(SystemName::Scripts, ACTION, job.slug.as_str(), kind);
        if finished.code != Some(0) {
            return Err(failure(SystemErrorKind::Exited(finished.code)));
        }
        if finished.is_stdout_cut {
            return Err(failure(SystemErrorKind::Unparsable));
        }
        Ok(String::from_utf8_lossy(&finished.stdout)
            .trim_end_matches('\n')
            .to_string())
    }
}

/// The text of a whole answer.
fn whole_text(finished: &Finished) -> Option<String> {
    (!finished.is_stdout_cut).then(|| String::from_utf8_lossy(&finished.stdout).into_owned())
}

impl Scripts for BashScripts {
    fn vault_usage(&self) -> String {
        let finished = self.run(Run {
            action: "ask the state of the vault with",
            script: self.vault.as_deref(),
            args: &["usage"],
            environment: &self.vault_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(VAULT_USAGE_TIME_LIMIT),
        });
        finished
            .ok()
            .and_then(|finished| whole_text(&finished))
            .unwrap_or_default()
    }

    fn start_job(&self, job: &JobSpec) -> Result<String> {
        self.started_unit(job)
            .map_err(|error| Error::failed("the job could not be started").because(error))
    }

    fn remote(&self, args: &[&str], stdin: Option<&Secret>) -> Option<(i32, String)> {
        let finished = self.run(Run {
            action: "run",
            script: self.remote.as_deref(),
            args,
            environment: &self.remote_environment,
            streams: Streams::Unkept {
                stdin: stdin.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(REMOTE_TIME_LIMIT),
        });
        // the caller has one answer for every way of not getting one: the other side is told "not possible now"
        let finished = finished.ok()?;
        Some((finished.code.unwrap_or(-1), whole_text(&finished)?))
    }

    fn emit_event(
        &self,
        kind: &str,
        subject: &str,
        level: &str,
        payload: &str,
    ) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "write the event";
        let script = self.in_folder("lib/event-emit.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            // `-`: the event has no text
            args: &[kind, subject, "-", "--level", level, "--payload", payload],
            environment: &self.event_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(EMIT_EVENT_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, kind)
    }

    fn refresh_live(&self, resources: &[String]) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "refresh the live state with";
        let script = self.in_folder("live.sh");
        let unknown = unknown_refresh_kinds(resources);
        let mut args = vec!["refresh"];
        if resources.is_empty() || !unknown.is_empty() {
            args.push("--all");
        } else {
            args.extend(resources.iter().map(String::as_str));
        }
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &args,
            environment: &self.live_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(REFRESH_LIVE_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, "live.sh")?;
        if unknown.is_empty() {
            return Ok(());
        }
        // every topic was asked for; the caller logs this as one problem of the job (one journal line)
        Err(SystemError::new(
            SystemName::Scripts,
            "refresh every topic, as no row resource.<kind> names its topics, for",
            unknown.join(","),
            SystemErrorKind::Refused,
        ))
    }

    fn notify(
        &self,
        category: &str,
        title: &str,
        message: &str,
    ) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "send the push with";
        let script = self.in_folder("notify.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &["--category", category, title, message],
            environment: &self.notify_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(NOTIFY_TIME_LIMIT),
        })?;
        // the object is the script, never the message
        succeeded(&finished, ACTION, "notify.sh")
    }

    fn instance_users(&self, name: &InstanceName) -> std::result::Result<Vec<String>, SystemError> {
        const ACTION: &str = "list the services of";
        let script = self.in_folder("manage-ct.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &[name.as_str(), "--users"],
            environment: &self.instance_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(INSTANCE_USERS_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, name.as_str())?;
        let text = whole_text(&finished).ok_or_else(|| {
            SystemError::new(
                SystemName::Scripts,
                ACTION,
                name.as_str(),
                SystemErrorKind::Unparsable,
            )
        })?;
        Ok(text
            .lines()
            .filter_map(|line| line.split('\t').next())
            .filter(|user| !user.is_empty())
            .map(str::to_string)
            .collect())
    }
}

/// Ok for exit code 0, else `exited` with the code.
fn succeeded(
    finished: &Finished,
    action: &'static str,
    object: &str,
) -> std::result::Result<(), SystemError> {
    match finished.code {
        Some(0) => Ok(()),
        code => Err(SystemError::new(
            SystemName::Scripts,
            action,
            object,
            SystemErrorKind::Exited(code),
        )),
    }
}

/// The resource kinds that lib/event-topics.tsv gives a row `resource.<kind>` (tests check it). state-db.py reads `<kind>:<name>`
/// only for these; any other word with a colon is a counter of its own (`reads:jobs-records`), so another kind is never sent.
const REFRESH_KINDS: &[&str] = &["instance"];

/// The kinds of the words in `resources` that cannot be sent as they are: a kind without a row, or a name that is not `*` nor an
/// instance name. Each kind once, in order; a kind that is not a plain word is `?`, so no caller text reaches the journal.
fn unknown_refresh_kinds(resources: &[String]) -> Vec<String> {
    let mut unknown: Vec<String> = Vec::new();
    for word in resources {
        let (kind, name) = word.split_once(':').unwrap_or((word.as_str(), ""));
        let named = name == "*" || InstanceName::try_from(name.to_string()).is_ok();
        if REFRESH_KINDS.contains(&kind) && named {
            continue;
        }
        let plain = !kind.is_empty()
            && kind.len() <= 32
            && kind
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let shown = if plain { kind } else { "?" }.to_string();
        if !unknown.contains(&shown) {
            unknown.push(shown);
        }
    }
    unknown
}

#[cfg(test)]
mod tests;
