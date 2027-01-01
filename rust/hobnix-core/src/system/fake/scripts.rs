//! The fake of the scripts: it answers as a test tells it and records the change calls.

use super::Changes;
use crate::locks::InstanceName;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::fake::FakeFollower;
use crate::system::{JobSpec, LineFollower, LiveRead, Push, Scripts, SysChange};
use crate::system::{ProgramAnswer, ProgramCall};
use crate::system::{StageAnswer, StageCheck, UpdateFacts};
use crate::{Error, Result, Secret};

/// Scripts that answer as told.
#[derive(Debug, Default)]
pub struct FakeScripts {
    /// What `vault.sh usage` prints.
    pub vault_usage: &'static str,
    /// What remote.sh answers.
    pub remote: Option<(i32, &'static str)>,
    /// What `manage-ct.sh <name> --users` names: the services of every instance.
    pub instance_users: Vec<&'static str>,
    /// What overview-status.sh answers: its exit code and its facts.
    pub overview_status: Option<(i32, &'static str)>,
    /// What `storage-incident.sh --alert-line` prints.
    pub incident_alert_line: &'static str,
    /// What the checks of a staged package say; None: they pass.
    pub stage_refusal: Option<(&'static str, Option<&'static str>)>,
    /// What an update would bring; None: the installed copy is the newest one.
    pub update: Option<UpdateFacts>,
    /// The services of an installed package.
    pub package_services: Vec<&'static str>,
    /// What `hs sys <words>` answers: the words joined by a space, the exit code and the output.
    pub sys_reads: Vec<(&'static str, i32, &'static str)>,
    /// What `hs sys <words>` follows: the words joined by a space and the lines it prints before it ends.
    pub follows: Vec<(&'static str, Vec<&'static str>)>,
    /// What a read of the live collector answers: the words joined by a space, the exit code, the output and the error output.
    pub live_reads: Vec<(&'static str, i32, &'static str, &'static str)>,
    /// What `hs_ext.py collector-list` prints; None: it does not run. A test may change it while the collector runs.
    pub extension_list: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// The capabilities that are off; every other one is on.
    pub capabilities_off: Vec<&'static str>,
    /// What `hs sys <words>` prints as bytes: the words joined by a space and the bytes (a missing entry is a run that did not succeed).
    pub sys_bytes: Vec<(&'static str, &'static [u8])>,
    /// What `hs sys <words>` of a plan or start answers, as `sys_reads`.
    pub sys_changes: Vec<(&'static str, i32, &'static str)>,
    /// What `docker-registry-change.sh --internal <words>` answers: the words joined by a space, the exit code and the output.
    pub registry_scripts: Vec<(&'static str, i32, &'static str)>,
    /// The exit code and output of an unlock (the first one is used).
    pub unlocks: Vec<(i32, &'static str)>,
    /// When set, every script fails this way: a time-out, say.
    pub failure: Option<SystemErrorKind>,
    /// What `event-notify.sh --spools` names.
    pub event_spools: Vec<String>,
    /// The change calls.
    pub changes: Changes,
    /// What the programs of package operations answer, first first; none left is a failed one.
    pub programs: std::sync::Mutex<Vec<ProgramAnswer>>,
}

impl FakeScripts {
    fn outcome(&self, object: &str) -> std::result::Result<(), SystemError> {
        self.failure.map_or(Ok(()), |kind| {
            Err(SystemError::new(SystemName::Scripts, "run", object, kind))
        })
    }
}

impl Scripts for FakeScripts {
    fn stage_check(&self, check: &StageCheck<'_>) -> std::result::Result<StageAnswer, SystemError> {
        self.outcome("pkg.py")?;
        Ok(match self.stage_refusal {
            None => StageAnswer::Passed,
            Some((reason, code)) => StageAnswer::Refused {
                reason: format!("{}: {reason}", check.name),
                code: code.map(str::to_string),
            },
        })
    }

    fn migrate_repositories(&self) -> std::result::Result<(), SystemError> {
        self.outcome("pkg.py")
    }

    fn update_facts(&self, _name: &str) -> std::result::Result<UpdateFacts, SystemError> {
        self.outcome("pkg.py")?;
        Ok(self.update.clone().unwrap_or(UpdateFacts::Current))
    }

    fn update_changes(
        &self,
        name: &str,
        tag: &str,
        _seen: &str,
    ) -> std::result::Result<String, SystemError> {
        self.outcome("pkg.py")?;
        Ok(format!("changes of {name} to {tag}\n"))
    }

    fn package_services(
        &self,
        _current: &str,
        _name: &str,
    ) -> std::result::Result<Vec<String>, SystemError> {
        Ok(self
            .package_services
            .iter()
            .map(ToString::to_string)
            .collect())
    }

    fn package_program(&self, call: &ProgramCall<'_>) -> Result<ProgramAnswer> {
        self.changes.record(format!(
            "program {} {} {} confine={} limit={}",
            call.program,
            call.words.join(" "),
            call.input,
            call.confine.unwrap_or("-"),
            call.limit_s
        ));
        let mut programs = self
            .programs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if programs.is_empty() {
            return Err(Error::failed("the operation could not be run"));
        }
        Ok(programs.remove(0))
    }

    fn vault_usage(&self) -> String {
        match self.failure {
            Some(_) => String::new(),
            None => self.vault_usage.to_string(),
        }
    }

    fn start_job(&self, job: &JobSpec) -> Result<String> {
        self.changes
            .record(format!("start_job {} {}", job.slug, job.argv.join(" ")));
        self.outcome(&job.slug).map_err(Error::from)?;
        Ok(format!("hs-job-{}-1", job.slug))
    }

    /// The secret is recorded as a line of its own, so that a test sees by which way it came.
    fn remote(&self, args: &[&str], stdin: Option<&Secret>) -> Option<(i32, String)> {
        self.changes.record(format!("remote {}", args.join(" ")));
        if let Some(secret) = stdin {
            self.changes.record(format!("stdin {}", secret.expose()));
        }
        self.outcome("remote.sh").ok()?;
        self.remote.map(|(code, output)| (code, output.to_string()))
    }

    fn emit_event(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        level: Option<&str>,
        payload: Option<&str>,
    ) -> std::result::Result<(), SystemError> {
        let level = level.unwrap_or("-");
        let payload = payload.unwrap_or("-");
        self.changes.record(format!(
            "emit_event {kind} {subject} {text} {level} {payload}"
        ));
        self.outcome(kind)
    }

    fn write_event(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        payload: Option<&str>,
    ) -> std::result::Result<(), SystemError> {
        let payload = payload.unwrap_or("-");
        self.changes
            .record(format!("write_event {kind} {subject} {text} {payload}"));
        self.outcome(kind)
    }

    fn refresh_live(&self, resources: &[String]) -> std::result::Result<(), SystemError> {
        self.changes
            .record(format!("refresh_live {}", resources.join(" ")));
        self.outcome("live.sh")
    }

    /// Recorded as `sys_follow <words> as <actor>`; the lines are the ones named for the words joined by a space, else the program does not
    /// start (`NotFound`).
    fn sys_follow(
        &self,
        argv: &[String],
        actor: &str,
    ) -> std::result::Result<Box<dyn LineFollower>, SystemError> {
        let words = argv.join(" ");
        self.changes
            .record(format!("sys_follow {words} as {actor}"));
        match self.follows.iter().find(|(name, _)| *name == words) {
            Some((_, lines)) => Ok(Box::new(FakeFollower {
                lines: lines.iter().map(|line| (*line).to_owned()).collect(),
            })),
            None => Err(SystemError::new(
                SystemName::Scripts,
                "follow",
                "hs sys",
                SystemErrorKind::NotFound,
            )),
        }
    }

    fn demand_put(&self, topics: &[String]) -> std::result::Result<(), SystemError> {
        self.changes
            .record(format!("demand_put {}", topics.join(" ")));
        self.outcome("state-db.py")
    }

    fn live_sample(&self, topic: &str, ms: u32) -> std::result::Result<(), SystemError> {
        self.changes.record(format!("live_sample {topic} {ms}"));
        self.outcome("state-db.py")
    }

    fn refresh_topics(&self, topics: &[String]) -> std::result::Result<(), SystemError> {
        self.changes
            .record(format!("refresh_topics {}", topics.join(" ")));
        self.outcome("live.sh")
    }

    fn bump_job_records(&self) -> std::result::Result<(), SystemError> {
        self.changes.record("bump_job_records".to_string());
        self.outcome("lib/job-bump.sh")
    }

    fn notify(
        &self,
        category: &str,
        title: &str,
        message: &str,
    ) -> std::result::Result<(), SystemError> {
        self.changes
            .record(format!("notify {category} {title}: {message}"));
        self.outcome("notify.sh")
    }

    fn push(&self, push: &Push) -> std::result::Result<(), SystemError> {
        let priority = push.priority.as_deref().unwrap_or("-");
        let payload = push
            .payload_file
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_else(|| "-".to_string());
        self.changes.record(format!(
            "push {} {priority} {}: {} {payload}",
            push.category, push.title, push.message
        ));
        self.outcome(&push.title)
    }

    fn event_spools(&self) -> std::result::Result<Vec<String>, SystemError> {
        self.outcome("event-notify.sh")?;
        Ok(self.event_spools.clone())
    }

    fn instance_users(&self, name: &InstanceName) -> std::result::Result<Vec<String>, SystemError> {
        self.outcome(name.as_str())?;
        Ok(self
            .instance_users
            .iter()
            .map(ToString::to_string)
            .collect())
    }

    fn overview_status(&self) -> Option<(i32, String)> {
        self.changes.record("overview_status".to_string());
        self.outcome("overview-status.sh").ok()?;
        self.overview_status
            .map(|(code, output)| (code, output.to_string()))
    }

    fn incident_alert_line(&self) -> String {
        self.changes.record("incident_alert_line".to_string());
        self.outcome("storage-incident.sh")
            .map_or_else(|_| String::new(), |()| self.incident_alert_line.to_string())
    }

    /// Recorded as `sys_read <words> as <actor>`; the answer is the one named for the words joined by a space, else 127 and nothing.
    fn sys_read(&self, argv: &[String], actor: &str) -> (i32, String) {
        let words = argv.join(" ");
        self.changes.record(format!("sys_read {words} as {actor}"));
        self.sys_reads
            .iter()
            .find(|(name, _, _)| *name == words)
            .map_or((127, String::new()), |(_, code, output)| {
                (*code, (*output).to_string())
            })
    }

    /// Recorded as `hs_quiet <words>`; the answer is the one named in `sys_reads` for the words joined by a space, else 0.
    fn hs_quiet(&self, words: &[&str]) -> i32 {
        let line = words.join(" ");
        self.changes.record(format!("hs_quiet {line}"));
        self.sys_reads
            .iter()
            .find(|(name, _, _)| *name == line)
            .map_or(0, |(_, code, _)| *code)
    }

    /// Recorded as `sys_bytes <words> as <actor>`; the bytes named for the words joined by a space when they fit `limit`, else None.
    fn sys_bytes(&self, argv: &[String], actor: &str, limit: usize) -> Option<Vec<u8>> {
        let words = argv.join(" ");
        self.changes.record(format!("sys_bytes {words} as {actor}"));
        self.sys_bytes
            .iter()
            .find(|(name, _)| *name == words)
            .map(|(_, bytes)| bytes.to_vec())
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= limit)
    }

    /// Recorded as `topic_bump <words>`.
    fn topic_bump(&self, words: &[String]) {
        self.changes
            .record(format!("topic_bump {}", words.join(" ")));
    }

    fn extension_list(&self) -> Option<String> {
        self.extension_list
            .lock()
            .ok()
            .and_then(|list| list.clone())
    }

    /// Recorded as `live_read <words>`; the answer is the one named for the words joined by a space, else 127, no output and `not run`.
    fn live_read(&self, words: &[String]) -> LiveRead {
        let joined = words.join(" ");
        self.changes.record(format!("live_read {joined}"));
        self.live_reads
            .iter()
            .find(|(name, _, _, _)| *name == joined)
            .map_or_else(
                || LiveRead {
                    code: 127,
                    out: String::new(),
                    err: "not run".to_string(),
                },
                |(_, code, out, err)| LiveRead {
                    code: *code,
                    out: (*out).to_string(),
                    err: (*err).to_string(),
                },
            )
    }

    /// Recorded as `capability_on <name>`; on unless `capabilities_off` names it.
    fn capability_on(&self, name: &str) -> bool {
        self.changes.record(format!("capability_on {name}"));
        !self.capabilities_off.contains(&name)
    }

    /// Recorded as `sys_change <words> as <actor> request <id or -> stdin <text or ->`; the answer is found as in `sys_read`.
    /// Recorded as `unlock <line>` (the line without its line end); the answer is the one named in `unlocks`, else exit code 127.
    fn unlock(&self, line: &Secret) -> (i32, String) {
        self.changes
            .record(format!("unlock {}", line.expose().trim_end()));
        self.unlocks
            .first()
            .map_or((127, String::new()), |(code, output)| {
                (*code, (*output).to_string())
            })
    }

    /// Recorded as `registry_script <words> stdin <length or ->`: the input of the script is a token, so its text is never recorded.
    fn registry_script(&self, words: &[&str], stdin: Option<&Secret>) -> (i32, String) {
        let words = words.join(" ");
        self.changes.record(format!(
            "registry_script {words} stdin {}",
            stdin.map_or_else(|| "-".to_string(), |token| token.expose().len().to_string())
        ));
        self.registry_scripts
            .iter()
            .find(|(name, _, _)| *name == words)
            .map_or((127, String::new()), |(_, code, output)| {
                (*code, (*output).to_string())
            })
    }

    fn sys_change(&self, change: &SysChange<'_>) -> (i32, String) {
        let words = change.argv.join(" ");
        let request = change.request.map_or("-", |id| id.as_str());
        let stdin = change.stdin.map_or("-", Secret::expose);
        self.changes.record(format!(
            "sys_change {words} as {} request {request} stdin {stdin}",
            change.actor
        ));
        self.sys_changes
            .iter()
            .find(|(name, _, _)| *name == words)
            .map_or((127, String::new()), |(_, code, output)| {
                (*code, (*output).to_string())
            })
    }
}
