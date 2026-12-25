//! The bash scripts the core still calls while they exist (ADR 0036 SA2). Their answers are lines of text. A script can read and
//! write secrets, so no error takes in anything a script read or wrote (SA8).

mod contract;
mod demand;
mod environment;
mod finished;
mod job;
mod live_read;
mod notify;
mod refresh;
mod registry;
mod run;
mod sample;
mod sys_change;
mod sys_follow;
mod sys_read;
mod unlock;

pub use self::contract::{JobSpec, LiveRead, Push, Scripts, SysChange};
use self::environment::{Caller, Environment};
use self::finished::{succeeded, whole_text};
use self::run::Run;
use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::follow::LineFollower;
use super::process::{Stderr, Stdin, Streams};
use super::program::Program;
use crate::locks::InstanceName;
use crate::{Error, Result, Secret};
use std::ffi::OsString;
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
/// `_hs_job_bump` gives state-db.py 5 s, as job-record.py does.
const BUMP_JOB_RECORDS_TIME_LIMIT: Duration = Duration::from_secs(10);
/// manage-ct.sh asks Incus twice and lists the processes inside the instance.
const INSTANCE_USERS_TIME_LIMIT: Duration = Duration::from_secs(30);
/// web-serve.py gives `hs sys status` 15 s for the facts of the sign-in page.
const OVERVIEW_STATUS_TIME_LIMIT: Duration = Duration::from_secs(15);
/// How much of the answer of a script is kept; a longer one counts as no answer.
/// How long the alert line of a storage incident may take.
const INCIDENT_ALERT_TIME_LIMIT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: usize = 1 << 20;

/// The scripts of this installation, run with bash.
#[derive(Debug)]
pub(crate) struct BashScripts {
    bash: Option<Program>,
    /// `HS_PYTHON`, else `python3`: for state-db.py, which [`Scripts::write_event`] runs itself.
    python: Option<Program>,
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
    bump_environment: Environment,
    instance_environment: Environment,
    notify_environment: Environment,
    channel_environment: Environment,
    registry_environment: Environment,
    spool_environment: Environment,
    overview_environment: Environment,
    incident_environment: Environment,
    /// `HS_STORAGE_INCIDENT`: the script the health check asks for the alert line, else storage-incident.sh of the folder.
    incident_script: Option<String>,
    /// The program and environment of `hs sys` reads.
    sys: sys_read::SysRead,
    /// [`START_JOB_TIME_LIMIT`]; a field so that a test does not have to wait that long.
    start_job_time_limit: Duration,
}

impl BashScripts {
    pub(crate) fn new(config: &Config) -> BashScripts {
        let environment = |lists, caller| Environment::of(config, lists, caller);
        BashScripts {
            bash: config.program("bash"),
            python: config.program(config.filled("HS_PYTHON").unwrap_or("python3")),
            search_path: config.search_path().to_os_string(),
            folder: config.scripts_folder().map(str::to_string),
            vault: config.vault_script(),
            remote: config.remote_script(),
            vault_environment: environment(environment::VAULT_USAGE, Caller::OrUi),
            job_environment: environment(environment::START_JOB, Caller::OrUi),
            remote_environment: environment(environment::REMOTE_SCRIPT, Caller::AsGiven),
            event_environment: environment(environment::EMIT_EVENT, Caller::AsGiven),
            live_environment: environment(environment::REFRESH_LIVE, Caller::AsGiven),
            bump_environment: environment(environment::BUMP_JOB_RECORDS, Caller::AsGiven),
            instance_environment: environment(environment::MANAGE_CT_USERS, Caller::AsGiven),
            notify_environment: environment(environment::NOTIFY_SCRIPT, Caller::AsGiven),
            channel_environment: environment(environment::CHANNEL_SCRIPT, Caller::OrUi),
            registry_environment: environment(environment::REGISTRY_SCRIPT, Caller::AsGiven),
            spool_environment: environment(environment::EVENT_SPOOLS, Caller::AsGiven),
            overview_environment: environment(environment::OVERVIEW_STATUS, Caller::AsGiven),
            incident_environment: environment(environment::STORAGE_INCIDENT_ALERT, Caller::AsGiven),
            incident_script: config.filled("HS_STORAGE_INCIDENT").map(str::to_string),
            sys: sys_read::SysRead::of(config),
            start_job_time_limit: START_JOB_TIME_LIMIT,
        }
    }

    /// A file under the folder of the scripts.
    fn in_folder(&self, file: &str) -> Option<String> {
        self.folder
            .as_ref()
            .map(|folder| format!("{folder}/{file}"))
    }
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
        text: &str,
        level: Option<&str>,
        payload: Option<&str>,
    ) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "write the event";
        let script = self.in_folder("lib/event-emit.sh");
        // no text at all is what `event_emit kind subject` says; an empty text is stored the same way
        let mut args = vec![kind, subject];
        if !text.is_empty() {
            args.push(text);
        }
        if let Some(level) = level {
            args.extend(["--level", level]);
        }
        if let Some(payload) = payload {
            args.extend(["--payload", payload]);
        }
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &args,
            environment: &self.event_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(EMIT_EVENT_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, kind)
    }

    fn write_event(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        payload: Option<&str>,
    ) -> std::result::Result<(), SystemError> {
        self.state_db_emit(kind, subject, text, payload)
    }

    fn refresh_live(&self, resources: &[String]) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "refresh the live state with";
        let script = self.in_folder("live.sh");
        let (args, unknown) = refresh::arguments(resources);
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
        refresh::unnamed(&unknown)
    }

    fn sys_follow(
        &self,
        argv: &[String],
        actor: &str,
    ) -> std::result::Result<Box<dyn LineFollower>, SystemError> {
        self.run_sys_follow(argv, actor)
    }

    fn demand_put(&self, topics: &[String]) -> std::result::Result<(), SystemError> {
        self.state_db_demand(topics)
    }

    fn live_sample(&self, topic: &str, ms: u32) -> std::result::Result<(), SystemError> {
        self.state_db_sample(topic, ms)
    }

    fn refresh_topics(&self, topics: &[String]) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "refresh the topics with";
        let (args, left_out) = refresh::topic_arguments(topics);
        if args.len() > 1 {
            let script = self.in_folder("live.sh");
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
        }
        refresh::sent_all(left_out)
    }

    fn notify(
        &self,
        category: &str,
        title: &str,
        message: &str,
    ) -> std::result::Result<(), SystemError> {
        self.send_notify(category, title, message)
    }

    fn push(&self, push: &Push) -> std::result::Result<(), SystemError> {
        self.send_push(push)
    }

    fn event_spools(&self) -> std::result::Result<Vec<String>, SystemError> {
        self.spool_folders()
    }

    fn bump_job_records(&self) -> std::result::Result<(), SystemError> {
        const ACTION: &str = "count the job records up with";
        let script = self.in_folder("lib/job-bump.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &[],
            environment: &self.bump_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(BUMP_JOB_RECORDS_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, "lib/job-bump.sh")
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

    fn overview_status(&self) -> Option<(i32, String)> {
        let script = self.in_folder("overview-status.sh");
        let finished = self.run(Run {
            action: "read the facts with",
            script: script.as_deref(),
            args: &[],
            environment: &self.overview_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(OVERVIEW_STATUS_TIME_LIMIT),
        });
        let finished = finished.ok()?;
        Some((finished.code.unwrap_or(-1), whole_text(&finished)?))
    }

    fn incident_alert_line(&self) -> String {
        let script = self
            .incident_script
            .clone()
            .or_else(|| self.in_folder("storage-incident.sh"));
        let finished = self.run(Run {
            action: "read the alert line of the storage incident with",
            script: script.as_deref(),
            args: &["--alert-line"],
            environment: &self.incident_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(INCIDENT_ALERT_TIME_LIMIT),
        });
        // `$(...)` keeps no trailing newline; every way of not getting a line is no line
        finished
            .ok()
            .and_then(|finished| whole_text(&finished))
            .map(|text| text.trim_end_matches('\n').to_string())
            .unwrap_or_default()
    }

    fn sys_read(&self, argv: &[String], actor: &str) -> (i32, String) {
        self.run_sys_read(argv, actor)
    }

    fn hs_quiet(&self, words: &[&str]) -> i32 {
        self.run_hs_quiet(words)
    }

    fn sys_bytes(&self, argv: &[String], actor: &str, limit: usize) -> Option<Vec<u8>> {
        self.run_sys_bytes(argv, actor, limit)
    }

    fn live_read(&self, words: &[String]) -> LiveRead {
        self.run_live_read(words)
    }

    fn capability_on(&self, name: &str) -> bool {
        self.run_capability_on(name)
    }

    fn channel_script(&self, words: &[&str], stdin: Option<&Secret>) -> (i32, String) {
        self.run_channel_script(words, stdin)
    }

    fn registry_script(&self, words: &[&str], stdin: Option<&Secret>) -> (i32, String) {
        self.run_registry_script(words, stdin)
    }

    fn sys_change(&self, change: &SysChange<'_>) -> (i32, String) {
        self.run_sys_change(change)
    }

    fn unlock(&self, line: &Secret) -> (i32, String) {
        self.run_unlock(line)
    }
}

#[cfg(test)]
mod tests;
