//! Incus, through its client (ADR 0036 SA9): JSON (`incus list -f json`); a native client only by decision after the measurements of
//! ADR 0033 D11 (SA9).
//!
//! The full list this layer is to cover (SA11) is instances, storage volumes, volume snapshots, devices, exec and files. Only the
//! methods in use are written: today the list of instances, and the start and stop of one.

mod events;
mod list;
#[cfg(test)]
mod tests;

use self::events::{LIFECYCLE_ARGUMENTS, docker_arguments};
use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::follow::{Follower, LineFollower, Watch};
use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
use crate::locks::InstanceName;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

/// Just under the 90 s that scripts/live-collect.py waits for `hs sys ct list`: a slow list does not fail early (the shell it
/// replaces had no limit), and the client is still stopped here before the collector kills this program, which would leave the
/// client running. The web server waits only 30 s for this read (scripts/web-serve.py).
const LIST_TIME_LIMIT: Duration = Duration::from_secs(85);
/// A stop waits until the instance has shut down cleanly; the time rule of the job is the limit that counts, this one only ends a
/// client that hangs.
const CHANGE_TIME_LIMIT: Duration = Duration::from_mins(10);
/// How much of an answer is kept; a longer one counts as unreadable.
const OUTPUT_LIMIT: usize = 64 << 20;
/// What the client reads to find its server, its project and what it keeps about its user.
pub(super) const INCUS_ENVIRONMENT: [&str; 6] = [
    "HOME",
    "INCUS_CONF",
    "INCUS_DIR",
    "INCUS_PROJECT",
    "INCUS_REMOTE",
    "INCUS_SOCKET",
];

/// Incus.
pub trait Incus: fmt::Debug + Send + Sync {
    /// Read. Every instance of the project the client is set to (the default project unless it is told otherwise) with its state,
    /// in the order of `incus list`.
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started, `TimedOut`, `Exited` with what the client said when it ends without success,
    /// `Unparsable` when its answer is not what Incus documents.
    fn instances(&self) -> Result<Vec<Instance>, SystemError>;

    /// Read. Runs a fixed command inside the instance `name` (`incus exec <name> -- <command>`, nothing on its input) and gives what it
    /// printed. Only for commands the core itself builds: the caller never passes a word that a person typed (ADR 0036 SA12).
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started, `TimedOut`, `Exited` with what the client said when it ends without success
    /// (also when the command inside does), `Unparsable` when the answer is longer than can be kept.
    fn exec(&self, name: &InstanceName, command: &[&str]) -> Result<String, SystemError>;

    /// Change. Runs a fixed command inside the instance `name` (`incus exec <name> -- <command>`, nothing on its input) and waits for it.
    /// Only for commands the core itself builds; a word that a person typed is first checked against what the directory knows (ADR 0036 SA12).
    ///
    /// # Errors
    /// As [`Incus::exec`].
    fn run_in(&self, name: &InstanceName, command: &[&str]) -> Result<(), SystemError>;

    /// Change. As [`Incus::run_in`], with `input` on the standard input of the command, then its end. For text that is not a
    /// credential (a change as LDIF, say): the error output of the command is not kept.
    ///
    /// # Errors
    /// As [`Incus::run_in`]; the error carries no text of the command.
    fn run_in_with_input(
        &self,
        name: &InstanceName,
        command: &[&str],
        input: &Secret,
    ) -> Result<(), SystemError>;

    /// Read. As [`Incus::exec`], stopped after `limit` instead of the time limit of a list (a hung instance must not hold up a check).
    ///
    /// # Errors
    /// As [`Incus::exec`].
    fn exec_within(
        &self,
        name: &InstanceName,
        command: &[&str],
        limit: Duration,
    ) -> Result<String, SystemError>;

    /// Read. The value of one config key of the instance `name` (`incus config get <name> <key>`), without its end of line; empty when the
    /// key is not set.
    ///
    /// # Errors
    /// As [`Incus::exec`].
    fn config_value(&self, name: &InstanceName, key: &str) -> Result<String, SystemError>;

    /// Change. Starts the instance `name` (`incus start`).
    ///
    /// # Errors
    /// As [`Incus::instances`]; `Exited` carries the first line of what the client said, such as an instance that is already running.
    fn start(&self, name: &InstanceName) -> Result<(), SystemError>;

    /// Change. Stops the instance `name` cleanly (`incus stop`).
    ///
    /// # Errors
    /// As [`Incus::start`].
    fn stop(&self, name: &InstanceName) -> Result<(), SystemError>;

    /// Change. Takes the instance `name` out of the boot start (`incus config unset <name> boot.autostart`).
    ///
    /// # Errors
    /// As [`Incus::start`].
    fn unset_boot_autostart(&self, name: &InstanceName) -> Result<(), SystemError>;

    /// Read. Follows the lifecycle events of Incus (`incus monitor --type=lifecycle --format=json`): one JSON line for each.
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started.
    fn follow_lifecycle(&self) -> Result<Box<dyn LineFollower>, SystemError>;

    /// Read. Follows the container, network and volume events of the Docker inside the instance `docker`
    /// (`incus exec docker -- docker events --format {{json .}} ...`): one JSON line for each.
    ///
    /// # Errors
    /// As [`Incus::follow_lifecycle`].
    fn follow_docker(&self) -> Result<Box<dyn LineFollower>, SystemError>;
}

/// What kind of machine an instance is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceType {
    /// The type `virtual-machine`.
    VirtualMachine,
    /// Every other type.
    Container,
}

/// One instance, as `incus list` reports it. A text is None when Incus gives no value (a missing key, `null` or `false`); an empty
/// text stays an empty text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The name.
    pub name: String,
    /// Virtual machine or container.
    pub instance_type: InstanceType,
    /// Such as `Running` or `Stopped`.
    pub status: Option<String>,
    /// The first IPv4 address of `eth0`, or of `enp5s0` when there is no `eth0`.
    pub ipv4: Option<String>,
    /// `limits.memory`.
    pub memory_limit: Option<String>,
    /// `limits.cpu`.
    pub cpu_limit: Option<String>,
    /// True when `boot.autostart` is `true`.
    pub is_autostart: bool,
    /// True when the device `eth0` has a MAC address of its own.
    pub has_pinned_mac: bool,
    /// `security.nesting`.
    pub nesting: Option<String>,
    /// The size of the device `root`.
    pub root_size: Option<String>,
    /// How many snapshots there are.
    pub snapshot_count: usize,
    /// When the last snapshot of the list was made.
    pub last_snapshot_created_at: Option<String>,
    /// Memory in use, in bytes.
    pub memory_usage: i64,
    /// CPU time used, in nanoseconds.
    pub cpu_usage: i64,
    /// How many disk devices are mounted somewhere else than `/`.
    pub bindings: usize,
    /// When the instance last started.
    pub last_used_at: Option<String>,
    /// `user.hs.managed_by`: what manages this instance.
    pub managed_by: Option<String>,
}

/// The [`Incus`] of this machine: its client program.
#[derive(Debug)]
pub(crate) struct IncusTool {
    /// What the client is called in the settings, for the error when there is none.
    name: String,
    /// None when no such program is found: a machine without Incus.
    program: Option<Program>,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
    /// [`LIST_TIME_LIMIT`]; a field so that a test does not have to wait that long.
    time_limit: Duration,
    /// [`OUTPUT_LIMIT`]; a field so that a test does not have to write that much.
    output_limit: usize,
}

impl IncusTool {
    pub(crate) fn new(config: &Config) -> IncusTool {
        let client = config.incus_name().to_string();
        IncusTool {
            program: config.program(&client),
            name: client,
            search_path: config.search_path().to_os_string(),
            environment: config
                .named(INCUS_ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
            time_limit: LIST_TIME_LIMIT,
            output_limit: OUTPUT_LIMIT,
        }
    }

    /// The whole standard output of a call that ended with success within `time_limit`. `action` and `object` name the call in an
    /// error. Only for a call whose error output cannot hold a secret: its first line becomes the detail of the error.
    fn read(
        &self,
        action: &'static str,
        object: &str,
        args: &[&str],
        time_limit: Duration,
    ) -> Result<Vec<u8>, SystemError> {
        let finished = self.call(action, object, args, time_limit, Streams::KeptErrors)?;
        let failure = |kind| SystemError::new(SystemName::Incus, action, object, kind);
        if finished.code != Some(0) {
            let said = String::from_utf8_lossy(&finished.stderr);
            return Err(failure(SystemErrorKind::Exited(finished.code)).with_detail(&said));
        }
        if finished.is_stdout_cut {
            return Err(failure(SystemErrorKind::Unparsable)
                .with_detail("the answer is too long or was not read to its end"));
        }
        Ok(finished.stdout)
    }

    /// One start of the client with these `streams`; the exit code is the caller's to judge.
    fn call(
        &self,
        action: &'static str,
        object: &str,
        args: &[&str],
        time_limit: Duration,
        streams: Streams<'_>,
    ) -> Result<Finished, SystemError> {
        let program = self.program.as_ref().ok_or_else(|| {
            let kind = SystemErrorKind::NotFound;
            SystemError::new(SystemName::Incus, action, self.name.as_str(), kind)
        })?;
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &environment,
            streams,
            time_limit: Some(time_limit),
            output_limit: self.output_limit,
            run_as: None,
        };
        process::run(&call, SystemName::Incus, action, object)
    }
}

impl IncusTool {
    /// Starts the client with `args` as a follower of its output.
    fn follow(&self, args: &[&str], object: &str) -> Result<Box<dyn LineFollower>, SystemError> {
        let action = "monitor";
        let program = self.program.as_ref().ok_or_else(|| {
            SystemError::new(
                SystemName::Incus,
                action,
                self.name.as_str(),
                SystemErrorKind::NotFound,
            )
        })?;
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let follower = Follower::start(&Watch {
            program,
            args,
            search_path: &self.search_path,
            env: &environment,
            system: SystemName::Incus,
            action,
            object,
            in_group: false,
            errors: Stderr::Dropped,
        })?;
        Ok(Box::new(follower))
    }
}

impl Incus for IncusTool {
    fn instances(&self) -> Result<Vec<Instance>, SystemError> {
        let answer = self.read(
            "list",
            "instances",
            &["list", "-f", "json"],
            self.time_limit,
        )?;
        list::parse(&answer)
    }

    fn exec(&self, name: &InstanceName, command: &[&str]) -> Result<String, SystemError> {
        self.exec_within(name, command, self.time_limit)
    }

    fn exec_within(
        &self,
        name: &InstanceName,
        command: &[&str],
        limit: Duration,
    ) -> Result<String, SystemError> {
        let mut args = vec!["exec", name.as_str(), "--"];
        args.extend_from_slice(command);
        let answer = self.read("exec", name.as_str(), &args, limit)?;
        Ok(String::from_utf8_lossy(&answer).into_owned())
    }

    fn config_value(&self, name: &InstanceName, key: &str) -> Result<String, SystemError> {
        let args = ["config", "get", name.as_str(), key];
        let answer = self.read("config get of", name.as_str(), &args, self.time_limit)?;
        let text = String::from_utf8_lossy(&answer);
        Ok(text.strip_suffix('\n').unwrap_or(&text).to_string())
    }

    fn run_in(&self, name: &InstanceName, command: &[&str]) -> Result<(), SystemError> {
        let mut args = vec!["exec", name.as_str(), "--"];
        args.extend_from_slice(command);
        self.read("exec", name.as_str(), &args, CHANGE_TIME_LIMIT)?;
        Ok(())
    }

    fn run_in_with_input(
        &self,
        name: &InstanceName,
        command: &[&str],
        input: &Secret,
    ) -> Result<(), SystemError> {
        let mut args = vec!["exec", name.as_str(), "--"];
        args.extend_from_slice(command);
        let streams = Streams::Unkept {
            stdin: Stdin::Secret(input),
            stderr: Stderr::Dropped,
        };
        let finished = self.call("exec", name.as_str(), &args, CHANGE_TIME_LIMIT, streams)?;
        match finished.code {
            Some(0) => Ok(()),
            code => Err(SystemError::new(
                SystemName::Incus,
                "exec",
                name.as_str(),
                SystemErrorKind::Exited(code),
            )),
        }
    }

    fn start(&self, name: &InstanceName) -> Result<(), SystemError> {
        let args = ["start", name.as_str()];
        self.read("start", name.as_str(), &args, CHANGE_TIME_LIMIT)?;
        Ok(())
    }

    fn stop(&self, name: &InstanceName) -> Result<(), SystemError> {
        let args = ["stop", name.as_str()];
        self.read("stop", name.as_str(), &args, CHANGE_TIME_LIMIT)?;
        Ok(())
    }

    fn follow_lifecycle(&self) -> Result<Box<dyn LineFollower>, SystemError> {
        self.follow(&LIFECYCLE_ARGUMENTS, "lifecycle")
    }

    fn follow_docker(&self) -> Result<Box<dyn LineFollower>, SystemError> {
        let args = docker_arguments();
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        self.follow(&words, "docker events")
    }

    fn unset_boot_autostart(&self, name: &InstanceName) -> Result<(), SystemError> {
        let args = ["config", "unset", name.as_str(), "boot.autostart"];
        self.read(
            "unset boot.autostart of",
            name.as_str(),
            &args,
            CHANGE_TIME_LIMIT,
        )?;
        Ok(())
    }
}
