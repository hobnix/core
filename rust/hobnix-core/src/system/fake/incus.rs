//! A fake of Incus: the instances a test puts in, and the change calls it keeps in order.

use super::{Changes, FakeFollower};
use crate::Secret;
use crate::locks::InstanceName;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::{Incus, Instance, LineFollower};
use std::collections::BTreeMap;

/// An Incus with these instances, or one that fails.
#[derive(Debug, Default)]
pub struct FakeIncus {
    pub(super) instances: Vec<Instance>,
    /// What [`Incus::instance_records`] gives.
    pub records: Vec<serde_json::Value>,
    /// When set, every call fails this way: a time-out, say.
    pub(super) failure: Option<SystemErrorKind>,
    /// When set, only the change calls fail this way; they are still recorded.
    pub change_failure: Option<SystemErrorKind>,
    /// The lines each [`Incus::follow_lifecycle`] gives, before its end.
    pub lifecycle: Vec<String>,
    /// The lines each [`Incus::follow_docker`] gives, before its end.
    pub docker: Vec<String>,
    /// What a command inside an instance prints, by `<instance> <word> <word> ...`; a command that is not here fails.
    pub exec_answers: BTreeMap<String, String>,
    /// The config keys of the instances, by `<instance> <key>`; a key that is not here is not set.
    pub config: BTreeMap<String, String>,
    /// The change calls.
    pub changes: Changes,
    /// What each [`Incus::run_in_with_input`] was given on its input, as `<instance> <text>`.
    pub inputs: Changes,
}

impl FakeIncus {
    /// An Incus with these instances.
    pub fn with(instances: Vec<Instance>) -> FakeIncus {
        FakeIncus {
            instances,
            ..FakeIncus::default()
        }
    }

    /// An Incus whose event streams give these lines, each before its end.
    pub fn following(lifecycle: Vec<String>, docker: Vec<String>) -> FakeIncus {
        FakeIncus {
            lifecycle,
            docker,
            ..FakeIncus::default()
        }
    }

    /// An Incus where every call fails as `kind`.
    pub fn failing(kind: SystemErrorKind) -> FakeIncus {
        FakeIncus {
            failure: Some(kind),
            ..FakeIncus::default()
        }
    }

    /// A follower of `lines`, or the failure of every call.
    fn followed(
        &self,
        object: &str,
        lines: &[String],
    ) -> Result<Box<dyn LineFollower>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(SystemName::Incus, "monitor", object, kind)),
            None => Ok(Box::new(FakeFollower {
                lines: lines.iter().cloned().collect(),
            })),
        }
    }

    /// Records the change `action` of `name`, which then fails as told.
    fn change(&self, action: &'static str, name: &InstanceName) -> Result<(), SystemError> {
        self.changes.record(format!("incus {action} {name}"));
        match self.failure.or(self.change_failure) {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                action,
                name.as_str(),
                kind,
            )),
            None => Ok(()),
        }
    }
}

impl Incus for FakeIncus {
    fn instance_records(&self) -> Result<Vec<serde_json::Value>, SystemError> {
        self.instances()?;
        Ok(self.records.clone())
    }

    fn exec(&self, name: &InstanceName, command: &[&str]) -> Result<String, SystemError> {
        self.read_inside(name, command)
    }

    fn run_in(&self, name: &InstanceName, command: &[&str]) -> Result<(), SystemError> {
        self.run_inside(name, command)
    }

    fn run_in_with_input(
        &self,
        name: &InstanceName,
        command: &[&str],
        input: &Secret,
    ) -> Result<(), SystemError> {
        self.inputs.record(format!("{name} {}", input.expose()));
        self.run_inside(name, command)
    }

    fn config_value(&self, name: &InstanceName, key: &str) -> Result<String, SystemError> {
        if let Some(kind) = self.failure {
            return Err(SystemError::new(
                SystemName::Incus,
                "config get of",
                name.as_str(),
                kind,
            ));
        }
        Ok(self
            .config
            .get(&format!("{name} {key}"))
            .cloned()
            .unwrap_or_default())
    }

    fn exec_within(
        &self,
        name: &InstanceName,
        command: &[&str],
        _limit: std::time::Duration,
    ) -> Result<String, SystemError> {
        self.exec(name, command)
    }

    fn instances(&self) -> Result<Vec<Instance>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "list",
                "instances",
                kind,
            )),
            None => Ok(self.instances.clone()),
        }
    }

    fn start(&self, name: &InstanceName) -> Result<(), SystemError> {
        self.change("start", name)
    }

    fn stop(&self, name: &InstanceName) -> Result<(), SystemError> {
        self.change("stop", name)
    }

    fn unset_boot_autostart(&self, name: &InstanceName) -> Result<(), SystemError> {
        self.change("unset boot.autostart", name)
    }

    fn follow_lifecycle(&self) -> Result<Box<dyn LineFollower>, SystemError> {
        self.followed("lifecycle", &self.lifecycle)
    }

    fn follow_docker(&self) -> Result<Box<dyn LineFollower>, SystemError> {
        self.followed("docker events", &self.docker)
    }
}
