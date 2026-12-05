//! A fake of every system for tests (ADR 0036 SA10): its state is in memory, a test says what fails, and the fakes keep the change
//! calls in order, never the reads (SA4). The tests of other crates (the daemon's) get it through the feature `fake`.

use super::error::{SystemError, SystemErrorKind, SystemName};
use super::{
    FlockMode, Followed, Incus, Instance, JobSpec, JobUnit, Kernel, LineFollower, Scripts,
    StartReport, Systemd, UnitName, UnitState,
};
use crate::locks::InstanceName;
use crate::{Error, Result, Secret};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The value behind `mutex`, also after a test thread panicked while it held it.
fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The change calls made on the fakes, shared with the test that looks at them.
#[derive(Debug, Clone, Default)]
pub struct Changes {
    calls: Arc<Mutex<Vec<String>>>,
}

impl Changes {
    /// Notes a change call.
    pub fn record(&self, call: String) {
        held(&self.calls).push(call);
    }

    /// The change calls so far, in order.
    pub fn calls(&self) -> Vec<String> {
        held(&self.calls).clone()
    }
}

/// What a [`FakeSystemd`] answers to [`Systemd::unit_states`], shared with the test that changes it between two looks.
#[derive(Debug, Clone, Default)]
pub struct FakeUnitStates {
    states: Arc<Mutex<Vec<UnitState>>>,
}

impl FakeUnitStates {
    /// From now on systemd answers with `states`; a unit without one has no block.
    pub fn set(&self, states: Vec<UnitState>) {
        *held(&self.states) = states;
    }

    fn of(&self, units: &[&str]) -> Vec<UnitState> {
        held(&self.states)
            .iter()
            .filter(|state| units.contains(&state.name.as_str()))
            .cloned()
            .collect()
    }
}

/// A systemd where the named units are active.
#[derive(Debug, Default)]
pub struct FakeSystemd {
    /// The units that are active for [`Systemd::unit_activity`].
    pub active: Vec<&'static str>,
    /// The answers of [`Systemd::unit_states`].
    pub states: FakeUnitStates,
    /// The change calls.
    pub changes: Changes,
    /// When set, a start of a unit fails this way: refused by systemd, say.
    pub start_failure: Option<SystemErrorKind>,
    /// When set, a stop of a unit fails this way.
    pub stop_failure: Option<SystemErrorKind>,
    /// When set, asking whether a unit is active fails this way: systemctl timed out, say. Following the units fails too.
    pub read_failure: Option<SystemErrorKind>,
    /// The lines each [`Systemd::follow_units`] gives, before its end.
    pub followed: Vec<String>,
}

impl Systemd for FakeSystemd {
    fn unit_activity(&self, unit: &str) -> std::result::Result<bool, SystemError> {
        match self.read_failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Systemd,
                "is-active",
                unit,
                kind,
            )),
            None => Ok(self.active.contains(&unit)),
        }
    }

    fn unit_states(&self, units: &[&str]) -> std::result::Result<Vec<UnitState>, SystemError> {
        match self.read_failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Systemd,
                "show",
                units.first().copied().unwrap_or_default(),
                kind,
            )),
            None => Ok(self.states.of(units)),
        }
    }

    /// A credential is recorded as `LoadCredential=<name>:<file name>`, as systemd is asked for it, never with its value.
    fn start_job_unit(&self, unit: &JobUnit<'_>) -> std::result::Result<StartReport, SystemError> {
        let name = unit.name().as_str();
        let loads: Vec<String> = unit
            .credentials()
            .iter()
            .map(|credential| {
                let file = credential.name;
                format!(" LoadCredential={file}:{name}.{file}")
            })
            .collect();
        self.changes.record(format!(
            "start_job_unit {name} {}{}",
            unit.args().join(" "),
            loads.concat()
        ));
        self.start_failure
            .map_or(Ok(StartReport::default()), |kind| {
                Err(SystemError::new(SystemName::Systemd, "start", name, kind))
            })
    }

    fn stop_unit(&self, unit: &UnitName) -> std::result::Result<(), SystemError> {
        self.changes.record(format!("stop_unit {}", unit.as_str()));
        self.stop_failure.map_or(Ok(()), |kind| {
            Err(SystemError::new(
                SystemName::Systemd,
                "stop",
                unit.as_str(),
                kind,
            ))
        })
    }

    fn follow_units(&self) -> std::result::Result<Box<dyn LineFollower>, SystemError> {
        match self.read_failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Systemd,
                "monitor",
                "units",
                kind,
            )),
            None => Ok(Box::new(FakeFollower {
                lines: self.followed.iter().cloned().collect(),
            })),
        }
    }
}

/// A followed program that prints its lines at once and then ends.
#[derive(Debug, Default)]
pub struct FakeFollower {
    /// The lines still to come.
    pub lines: VecDeque<String>,
}

impl LineFollower for FakeFollower {
    fn next_line(&mut self, _wait: std::time::Duration) -> Followed {
        self.lines
            .pop_front()
            .map_or(Followed::Ended, Followed::Line)
    }
}

/// A kernel that is up for `uptime` seconds, or fails that way; its random bytes are all 7.
#[derive(Debug)]
pub struct FakeKernel {
    /// The seconds since boot, or how reading them fails.
    pub uptime: std::result::Result<f64, SystemErrorKind>,
}

impl Default for FakeKernel {
    fn default() -> FakeKernel {
        FakeKernel { uptime: Ok(0.0) }
    }
}

impl Kernel for FakeKernel {
    fn uptime_seconds(&self) -> std::result::Result<f64, SystemError> {
        self.uptime
            .map_err(|kind| SystemError::new(SystemName::Kernel, "read", "uptime", kind))
    }

    fn fill_random(&self, buf: &mut [u8]) -> std::result::Result<(), SystemError> {
        buf.fill(7);
        Ok(())
    }

    fn flock_mode(&self, _pid: u32, _file: &Path) -> Option<FlockMode> {
        None
    }
}

/// A kernel where the listed processes hold the listed lock files; its other reads are those of [`FakeKernel::default`].
#[derive(Debug, Default)]
pub struct FakeLockKernel {
    /// Which process holds which lock file, and how.
    pub flocks: Vec<(u32, PathBuf, FlockMode)>,
}

impl Kernel for FakeLockKernel {
    fn uptime_seconds(&self) -> std::result::Result<f64, SystemError> {
        FakeKernel::default().uptime_seconds()
    }

    fn fill_random(&self, buf: &mut [u8]) -> std::result::Result<(), SystemError> {
        FakeKernel::default().fill_random(buf)
    }

    fn flock_mode(&self, pid: u32, file: &Path) -> Option<FlockMode> {
        self.flocks
            .iter()
            .find(|(holder, path, _)| *holder == pid && path == file)
            .map(|(_, _, mode)| *mode)
    }
}

/// An Incus with these instances, or one that fails.
#[derive(Debug, Default)]
pub struct FakeIncus {
    instances: Vec<Instance>,
    /// When set, every call fails this way: a time-out, say.
    failure: Option<SystemErrorKind>,
    /// When set, only the change calls fail this way; they are still recorded.
    pub change_failure: Option<SystemErrorKind>,
    /// The change calls.
    pub changes: Changes,
}

impl FakeIncus {
    /// An Incus with these instances.
    pub fn with(instances: Vec<Instance>) -> FakeIncus {
        FakeIncus {
            instances,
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

    /// Records the change `action` of `name`, which then fails as told.
    fn change(
        &self,
        action: &'static str,
        name: &InstanceName,
    ) -> std::result::Result<(), SystemError> {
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
    fn instances(&self) -> std::result::Result<Vec<Instance>, SystemError> {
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

    fn start(&self, name: &InstanceName) -> std::result::Result<(), SystemError> {
        self.change("start", name)
    }

    fn stop(&self, name: &InstanceName) -> std::result::Result<(), SystemError> {
        self.change("stop", name)
    }

    fn unset_boot_autostart(&self, name: &InstanceName) -> std::result::Result<(), SystemError> {
        self.change("unset boot.autostart", name)
    }
}

/// Scripts that answer as told.
#[derive(Debug, Default)]
pub struct FakeScripts {
    /// What `vault.sh usage` prints.
    pub vault_usage: &'static str,
    /// What remote.sh answers.
    pub remote: Option<(i32, &'static str)>,
    /// What `manage-ct.sh <name> --users` names: the services of every instance.
    pub instance_users: Vec<&'static str>,
    /// When set, every script fails this way: a time-out, say.
    pub failure: Option<SystemErrorKind>,
    /// The change calls.
    pub changes: Changes,
}

impl FakeScripts {
    fn outcome(&self, object: &str) -> std::result::Result<(), SystemError> {
        self.failure.map_or(Ok(()), |kind| {
            Err(SystemError::new(SystemName::Scripts, "run", object, kind))
        })
    }
}

impl Scripts for FakeScripts {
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

    fn refresh_live(&self, resources: &[String]) -> std::result::Result<(), SystemError> {
        self.changes
            .record(format!("refresh_live {}", resources.join(" ")));
        self.outcome("live.sh")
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

    fn instance_users(&self, name: &InstanceName) -> std::result::Result<Vec<String>, SystemError> {
        self.outcome(name.as_str())?;
        Ok(self
            .instance_users
            .iter()
            .map(ToString::to_string)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Host, InstanceType};

    #[test]
    fn the_fake_records_change_calls_and_not_reads() {
        let scripts = FakeScripts::default();
        let changes = scripts.changes.clone();
        let systemd = FakeSystemd {
            changes: changes.clone(),
            ..FakeSystemd::default()
        };
        let host = Host::with(
            Box::new(systemd),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        );
        host.systemd().is_unit_active("u");
        host.kernel().uptime_seconds().expect("uptime");
        host.kernel().fill_random(&mut [0; 4]).expect("random");
        host.scripts().vault_usage();
        assert_eq!(changes.calls(), Vec::<String>::new());
        host.scripts()
            .emit_event("a.b", "-", "-", Some("info"), Some("{}"))
            .expect("written");
        host.scripts().remote(&["grant"], None);
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("an id");
        let unit = JobUnit::new(&name, "test", &["job", "run", "x"]).expect("a unit");
        host.systemd().start_job_unit(&unit).expect("started");
        host.systemd().stop_unit(&name).expect("stopped");
        host.scripts()
            .refresh_live(&["a".to_string(), "b".to_string()])
            .expect("refreshed");
        assert_eq!(
            changes.calls(),
            [
                "emit_event a.b - - info {}",
                "remote grant",
                "start_job_unit hs-job-20261203-120000-test-abcd job run x",
                "stop_unit hs-job-20261203-120000-test-abcd",
                "refresh_live a b",
            ]
        );
    }

    #[test]
    fn the_fake_systemd_can_refuse_a_start() {
        let systemd = FakeSystemd {
            start_failure: Some(SystemErrorKind::Exited(Some(1))),
            ..FakeSystemd::default()
        };
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("an id");
        let unit = JobUnit::new(&name, "test", &[]).expect("a unit");
        let error = systemd.start_job_unit(&unit).expect_err("refused");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
        assert_eq!(systemd.changes.calls().len(), 1);
    }

    #[test]
    fn the_fake_sees_load_credential_and_never_the_value() {
        let systemd = FakeSystemd::default();
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("an id");
        let secret = Secret::new("hunter2");
        let credentials = [crate::system::UnitCredential {
            name: "pw",
            secret: &secret,
        }];
        let unit = JobUnit::new(&name, "test", &["job", "run", "x"])
            .and_then(|unit| unit.with_credentials(&credentials))
            .expect("a unit");
        let report = systemd.start_job_unit(&unit).expect("started");
        assert!(report.leftover.is_empty());
        let called = "hs-job-20261203-120000-test-abcd";
        assert_eq!(
            systemd.changes.calls(),
            [format!(
                "start_job_unit {called} job run x LoadCredential=pw:{called}.pw"
            )]
        );
        assert!(
            systemd
                .changes
                .calls()
                .iter()
                .all(|call| !call.contains("hunter2"))
        );
    }

    #[test]
    fn the_fake_incus_lists_what_it_was_given_or_fails() {
        let bundle = |incus| {
            Host::with(
                Box::new(FakeSystemd::default()),
                Box::new(FakeKernel::default()),
                Box::new(FakeScripts::default()),
            )
            .with_incus(Box::new(incus))
        };
        let web = Instance {
            name: "web".to_string(),
            instance_type: InstanceType::Container,
            status: None,
            ipv4: None,
            memory_limit: None,
            cpu_limit: None,
            is_autostart: false,
            has_pinned_mac: false,
            nesting: None,
            root_size: None,
            snapshot_count: 0,
            last_snapshot_created_at: None,
            memory_usage: 0,
            cpu_usage: 0,
            bindings: 0,
            last_used_at: None,
            managed_by: None,
        };
        let listed = bundle(FakeIncus::with(vec![web.clone()]))
            .incus()
            .instances();
        assert_eq!(listed.expect("a list"), [web]);
        let error = bundle(FakeIncus::failing(SystemErrorKind::TimedOut))
            .incus()
            .instances()
            .expect_err("told to fail");
        assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    }

    #[test]
    fn the_fake_incus_records_its_changes_and_fails_them_as_told() {
        let web = InstanceName::try_from("web".to_string()).expect("a name");
        let incus = FakeIncus::default();
        incus.start(&web).expect("started");
        incus.stop(&web).expect("stopped");
        incus.unset_boot_autostart(&web).expect("unset");
        incus.instances().expect("a list");
        assert_eq!(
            incus.changes.calls(),
            [
                "incus start web",
                "incus stop web",
                "incus unset boot.autostart web"
            ]
        );
        let refusing = FakeIncus {
            change_failure: Some(SystemErrorKind::Exited(Some(1))),
            ..FakeIncus::default()
        };
        let error = refusing.stop(&web).expect_err("told to fail");
        assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
        assert_eq!(refusing.changes.calls(), ["incus stop web"]);
        assert!(refusing.instances().is_ok());
    }

    #[test]
    fn a_scripted_failure_reaches_the_caller() {
        let scripts = FakeScripts {
            vault_usage: "state\topen\n",
            remote: Some((0, "")),
            failure: Some(SystemErrorKind::TimedOut),
            ..FakeScripts::default()
        };
        assert_eq!(scripts.vault_usage(), "");
        assert_eq!(scripts.remote(&[], None), None);
        let kernel = FakeKernel {
            uptime: Err(SystemErrorKind::NotFound),
        };
        assert!(kernel.uptime_seconds().is_err());
    }
}
