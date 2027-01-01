//! What the core asks of the bash scripts: the trait [`Scripts`] and the job it starts ([`JobSpec`]).

use super::super::error::SystemError;
use super::super::follow::LineFollower;
use crate::jobs::RequestId;
use crate::locks::InstanceName;
use crate::{Result, Secret};
use std::fmt;
use std::path::PathBuf;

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

    /// Change. Runs a program of a package's operation through `lib/ext_proto.py` (ADR 0010) and waits for its answer.
    ///
    /// # Errors
    /// `Failed` when the runner itself cannot run or gives no outcome.
    fn package_program(&self, call: &ProgramCall<'_>) -> Result<ProgramAnswer>;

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
    /// success also when it wrote nothing. `text` is `-` for an event without one, and empty for the call `event_emit <kind> <subject>` that names none; no `level` takes the level of the kind
    /// (lib/event-kinds.tsv), no `payload` writes none.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn emit_event(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        level: Option<&str>,
        payload: Option<&str>,
    ) -> std::result::Result<(), SystemError>;

    /// Change. Writes one event with `state-db.py emit` itself (`HS_PYTHON`, else `python3`), not through lib/event-emit.sh, so that
    /// a write that failed is an error: `<kind> <subject> <text> [--payload <payload>]`, the level of the kind. The event notifier
    /// keeps a spool file then, as event-notify.py did.
    ///
    /// # Errors
    /// When Python or the script cannot run, does not end in time or does not succeed (exit code other than 0).
    fn write_event(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        payload: Option<&str>,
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

    /// Change. Counts up `topics` in the state database (`live.sh refresh <topic>...`, as `live_refresh` in lib/live.sh): topics of
    /// lib/live-topics.tsv, `event:<kind>` and `@<group>`, as lib/unit-topics.tsv names them. A word that is no plain topic (letters,
    /// digits and `@:._-`, not starting with `-`) is left out; no topic left is no call.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed; `Refused`, with the count only, after a refresh that
    /// left words out.
    fn refresh_topics(&self, topics: &[String]) -> std::result::Result<(), SystemError>;

    /// Change. Leases `topics` for the collector (`state-db.py demand-put`, D14): what the open event streams want, `*` for every topic.
    /// No topic is no call. A word that is no topic, or more than 256 of them, is `Refused` and nothing runs.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed; `Refused` for words that cannot be leased.
    fn demand_put(&self, topics: &[String]) -> std::result::Result<(), SystemError>;

    /// Change. Writes one delay sample of the Live state page (`state-db.py live-sample <topic> <ms>`, #486): how long after `changed`
    /// the browser showed the new data. Only the topic and the number are kept. A topic that is no plain word (`[A-Za-z0-9_.@-]{1,64}`)
    /// or a delay over ten minutes is `Refused`, and nothing runs.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed; `Refused` for a sample that cannot be written.
    fn live_sample(&self, topic: &str, ms: u32) -> std::result::Result<(), SystemError>;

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

    /// Change. Sends one push of the event notifier through notify.sh with the words event-notify.py used (ADR 0005):
    /// `--category C [--payload-file F] TITLE MESSAGE [PRIORITY]`. Waits up to 3 minutes.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn push(&self, push: &Push) -> std::result::Result<(), SystemError>;

    /// Read. The spool folders where the media helpers leave their events (`event-notify.sh --spools`: `HS_EVENT_SPOOL`, else the
    /// folder `.hs-events` of the share `media`); none when there is no such share.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time, does not succeed or answers more than can be read.
    fn event_spools(&self) -> std::result::Result<Vec<String>, SystemError>;

    /// Change. Counts the change counter `reads:jobs-records` up after a job record was written (ADR 0005 rule 5), so that the web
    /// interface reads the records again: `_hs_job_bump` of lib/job.sh (lib/job-bump.sh), which is best effort, does nothing with
    /// `HS_JOB_NOBUMP` set and ends with success also when it counted nothing.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn bump_job_records(&self) -> std::result::Result<(), SystemError>;

    /// Read. The services that run in the instance `name`, in the order of `manage-ct.sh <name> --users` (the first field of each
    /// line): what goes down with a stop.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time, does not succeed or answers more than can be read.
    fn instance_users(&self, name: &InstanceName) -> std::result::Result<Vec<String>, SystemError>;

    /// Read. The checks of an install for a staged copy (`pkg.py stage-check`); nothing is written.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or ends in another way than passed or refused.
    fn stage_check(&self, check: &StageCheck<'_>) -> std::result::Result<StageAnswer, SystemError>;

    /// Change. Moves installed packages of a repository that a default one replaced to that one (`pkg.py repo migrate`).
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn migrate_repositories(&self) -> std::result::Result<(), SystemError>;

    /// Read. What an update of the installed package `name` would bring (`pkg.py update --facts`).
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or ends in another way than with facts or a refusal.
    fn update_facts(&self, name: &str) -> std::result::Result<UpdateFacts, SystemError>;

    /// Read. The file changes and permissions of the update that `facts` of `name` described, as `pkg.py update` prints them before
    /// it asks. Nothing is installed: it is not told to go on.
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or prints nothing.
    fn update_changes(
        &self,
        name: &str,
        tag: &str,
        seen: &str,
    ) -> std::result::Result<String, SystemError>;

    /// Read. The services that restart after the package `name` in `current` changed (`lib/pkg_restart.py --providers`).
    ///
    /// # Errors
    /// When the script cannot run, does not end in time or does not succeed.
    fn package_services(
        &self,
        current: &str,
        name: &str,
    ) -> std::result::Result<Vec<String>, SystemError>;

    /// Read. What overview-status.sh (`hs sys status`) prints, tab separated facts, and its exit code (-1 after a signal), whatever
    /// that code is. None when it cannot run, does not end within 15 s or answers more than can be read.
    fn overview_status(&self) -> Option<(i32, String)>;

    /// Read. The sentence `storage-incident.sh --alert-line` prints for the push message of the health check (`HS_STORAGE_INCIDENT` names
    /// another script), without its trailing newlines: empty when there is no incident, when the script fails, cannot run, does not end
    /// within 30 s or answers more than can be read. It only reads.
    fn incident_alert_line(&self) -> String;

    /// Read. What `hs sys <argv>` prints and its exit code (-1 after a signal), run for `actor` (`HS_ACTOR`) with the environment of this
    /// program, in 30 s at most: 124 and no output when it did not end in time, 127 and none when it could not run or answered more
    /// than can be kept. `argv` is an argument list of a row the allowlist took, never a command line.
    fn sys_read(&self, argv: &[String], actor: &str) -> (i32, String);

    /// Read. The bytes `hs sys <argv>` prints (a picture of a package), run for `actor` as `sys_read` runs, in 30 s at most. None when it
    /// cannot run, does not end in time, does not exit with 0, prints nothing or prints more than `limit` bytes; at most `limit + 1` bytes
    /// are ever held. `argv` is an argument list of a row the allowlist took, never a command line.
    fn sys_bytes(&self, argv: &[String], actor: &str, limit: usize) -> Option<Vec<u8>>;

    /// Change. The exit code of `hs <words>`, a command of a person that changes files of settings, with the environment of this program and
    /// `HS_QUIET_OK=1`; its output is dropped. In 60 s at most: 124 when it did not end in time, 127 when it could not run. Not for a
    /// change that runs under a lock of the core: such a command takes the lock itself.
    fn hs_quiet(&self, words: &[&str]) -> i32;

    /// Read. The lines of `hs sys <argv>` as they come (a log that is followed): the program runs in a process group of its own, which is
    /// killed when the handle is dropped, so what `hs` started goes with it. `argv` is an argument list of a row the allowlist took,
    /// never a command line; `actor` is `HS_ACTOR`. `Followed::Ended` when the program ends.
    ///
    /// # Errors
    /// `NotFound` when `hs` cannot be started.
    fn sys_follow(
        &self,
        argv: &[String],
        actor: &str,
    ) -> std::result::Result<Box<dyn LineFollower>, SystemError>;

    /// Read. One read of the live collector (`hs sys <words>` as `HS_CALLER=ui`, `live-collect.py` `hs_run`): the exit code, the output and
    /// the error output, in 90 s at most. At the time limit: 124, no output and the text `timeout after 90 s`; when it cannot run or
    /// answers more than can be kept: 127, no output and a text that says so.
    fn live_read(&self, words: &[String]) -> LiveRead;

    /// Change. Counts one change up for each word with `state-db.py topic-bump` (`cli_refresh` of `live_state.py`), in 10 s at most.
    /// Best effort: nothing tells whether it worked.
    fn topic_bump(&self, words: &[String]);

    /// Read. What `hs_ext.py collector-list` prints: the live reads and snapshot folders of the packages that are on, in 30 s at most.
    /// None when it cannot run or does not succeed.
    fn extension_list(&self) -> Option<String>;

    /// Read. Whether the capability `name` is on (`capability_on` of lib/capability.sh, as `cap_on` of `scripts/live_state.py` asks it, with
    /// the environment of [`Scripts::live_read`]). False when it is off, and when the question cannot be asked or takes more than 10 s.
    fn capability_on(&self, name: &str) -> bool;

    /// Change. What `hs sys <argv>` of a plan or start prints and its exit code, as [`Scripts::sys_read`] but with the input and
    /// request id of `change`, in 60 s at most.
    fn sys_change(&self, change: &SysChange<'_>) -> (i32, String);

    /// Change. Runs `docker-registry-change.sh --internal <words>` (`forget <host>`, `store <host> <user>`): the shape that only the core uses, with `stdin`
    /// (the token, one line) on its input; never in `words`. The exit code and the output, in one minute at most; 127 and no output when it could
    /// not run, 124 when it did not end in time.
    fn registry_script(&self, words: &[&str], stdin: Option<&Secret>) -> (i32, String);

    /// Change. Unlocks the storage: `hs sys unlock stdin` with `line` (the passphrase and its line end) on its input, in 180 s at most, in
    /// a transient unit of its own (`HS_WEB_UNLOCK_IN_UNIT` is not `0`): a service with a private mount namespace would mount the vault
    /// for itself alone. The exit code and output as [`Scripts::sys_read`] gives them; the output may repeat the passphrase.
    fn unlock(&self, line: &Secret) -> (i32, String);
}

/// What one read of the live collector gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRead {
    /// The exit code (-1 after a signal).
    pub code: i32,
    /// What the read printed.
    pub out: String,
    /// What it wrote to its error output.
    pub err: String,
}

/// One plan or start of the web interface.
#[derive(Debug, Clone, Copy)]
pub struct SysChange<'a> {
    /// The words after `hs sys`: a row the allowlist took, never a command line.
    pub argv: &'a [String],
    /// The person or token the request runs for (`HS_ACTOR`).
    pub actor: &'a str,
    /// The request id of a start (`HS_REQUEST_ID`).
    pub request: Option<&'a RequestId>,
    /// The input of the script (a password line, a selection, a document); never in `argv`.
    pub stdin: Option<&'a Secret>,
}

/// One call of a program of a package's operation (ADR 0045 O5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramCall<'a> {
    /// The path of the program in the package folder.
    pub program: &'a str,
    /// The command words of the request: the operation's name after the package.
    pub words: &'a [&'a str],
    /// The input fields as a JSON object; never a secret.
    pub input: &'a str,
    /// `cli`, `web` or `boot`.
    pub caller: &'a str,
    /// The package whose permissions confine the program; None: it runs as root (A5).
    pub confine: Option<&'a str>,
    /// The time limit in seconds, or the longest quiet time when `is_quiet_limit`.
    pub limit_s: u64,
    /// Whether `limit_s` is the longest time without a message and not one for the whole run.
    pub is_quiet_limit: bool,
}

/// What a program of an operation answered.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramAnswer {
    /// `ok`, `failed`, `timeout`, `cancelled`, `protocol_error` or `spawn_failed`.
    pub code: String,
    /// The text of a failed one, one line.
    pub message: String,
    /// `result.data` of an `ok` one.
    pub data: serde_json::Value,
}

/// One staged copy of a package to check.
#[derive(Debug, Clone, Copy)]
pub struct StageCheck<'a> {
    /// The package.
    pub name: &'a str,
    /// The folder the copy is in.
    pub folder: &'a str,
    /// The repository it comes from.
    pub repository: &'a str,
    /// The tag of the release.
    pub tag: &'a str,
    /// For an update, the new permissions that were accepted, comma separated; the copy may add no other. None for an install.
    pub accepted: Option<&'a str>,
}

/// What an update of an installed package would bring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateFacts {
    /// The installed copy is the newest one.
    Current,
    /// A newer release.
    Newer {
        /// Its tag.
        tag: String,
        /// One word for the release, the installed copy and the new permissions.
        seen: String,
        /// The permissions the installed copy does not have.
        permissions: Vec<String>,
    },
    /// The update is not offered.
    Refused {
        /// Why, in the words of the script.
        reason: String,
        /// The stable code, when the refusal has one.
        code: Option<String>,
    },
}

/// What the checks said of a staged copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageAnswer {
    /// It may be installed.
    Passed,
    /// It may not.
    Refused {
        /// Why, in the words of the check.
        reason: String,
        /// The stable code (scripts/lib/error-codes.tsv), when the refusal has one.
        code: Option<String>,
    },
}

/// One push message of the event notifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    /// The category of notify.sh: alarm, lock, problem, ok, start, stop or info.
    pub category: String,
    /// min, low, default, high or urgent; None: the category's own.
    pub priority: Option<String>,
    /// The first line of the message.
    pub title: String,
    /// The text below the title.
    pub message: String,
    /// A JSON file with the payload of the event, for the providers that show more.
    pub payload_file: Option<PathBuf>,
}
