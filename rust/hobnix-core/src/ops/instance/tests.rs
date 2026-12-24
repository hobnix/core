//! `instance start` and `instance stop` against the fake host.

use super::*;
use crate::Secret;
use crate::ops::{Change, CredentialName, JobContext};
use crate::system::fake::{Changes, FakeIncus, FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Instance, SystemErrorKind};
use serde_json::json;

/// An instance as Incus lists it, with nothing but its name and type.
pub(crate) fn instance(name: &str, instance_type: InstanceType) -> Instance {
    Instance {
        name: name.to_string(),
        instance_type,
        status: Some("Running".to_string()),
        ipv4: None,
        memory_limit: None,
        cpu_limit: None,
        is_autostart: true,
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
    }
}

/// A host whose Incus knows the container `web` and the virtual machine `win`, and the Incus change calls.
pub(crate) fn host(change_failure: Option<SystemErrorKind>) -> (Host, Changes) {
    let mut incus = FakeIncus::with(vec![
        instance("web", InstanceType::Container),
        instance("win", InstanceType::VirtualMachine),
    ]);
    incus.change_failure = change_failure;
    let changes = incus.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_incus(Box::new(incus));
    (host, changes)
}

fn name(text: &str) -> InstanceName {
    InstanceName::try_from(text.to_string()).expect("a name")
}

/// A job context that writes down what it was told.
#[derive(Debug, Default)]
struct Recording {
    seen: Vec<String>,
}

impl JobContext for Recording {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.seen.push(format!("step {text}"));
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        self.seen.push("safe point".to_string());
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        Err(Error::refused(format!("no password {name}")))
    }
}

fn start(instance: &str) -> start::StartInput {
    start::StartInput {
        instance: name(instance),
    }
}

fn stop(instance: &str, keep_off: bool) -> stop::StopInput {
    stop::StopInput {
        instance: name(instance),
        keep_off,
    }
}

#[test]
fn the_plans_have_the_steps_of_the_dry_run_and_change_nothing() {
    let (host, changes) = host(None);
    let started = InstanceStart::plan(&start("web"), &host).expect("a plan");
    assert_eq!(started.steps, ["start the instance"]);
    assert_eq!(started.confirm, None);
    let container = PowerFacts {
        exists: true,
        kind: "container".to_string(),
    };
    assert_eq!(started.facts, container);
    let stopped = InstanceStop::plan(&stop("win", false), &host).expect("a plan");
    assert_eq!(stopped.steps, ["stop the instance"]);
    assert_eq!(stopped.facts.kind, "virtual-machine");
    let kept_off = InstanceStop::plan(&stop("web", true), &host).expect("a plan");
    assert_eq!(kept_off.steps, ["stop the instance", "keep it off at boot"]);
    assert_eq!(kept_off.confirm, None);
    assert_eq!(changes.calls(), Vec::<String>::new());
}

#[test]
fn an_unknown_instance_is_refused_with_the_words_of_the_dry_run() {
    let (host, _) = host(None);
    for outcome in [
        InstanceStart::plan(&start("ghost"), &host).map(|_| ()),
        InstanceStop::plan(&stop("ghost", true), &host).map(|_| ()),
    ] {
        let error = outcome.expect_err("refused");
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
        assert_eq!(error.message(), "'ghost' does not exist.\nFix: hs ct list");
    }
}

#[test]
fn an_incus_that_cannot_list_fails_the_plan() {
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_incus(Box::new(FakeIncus::failing(SystemErrorKind::TimedOut)));
    assert!(InstanceStart::plan(&start("web"), &host).is_err());
}

#[test]
fn apply_starts_or_stops_and_keeps_it_off_only_when_asked() {
    let (host, changes) = host(None);
    let mut job = Recording::default();
    InstanceStart::apply(&start("web"), &mut job, &host).expect("started");
    InstanceStop::apply(&stop("web", false), &mut job, &host).expect("stopped");
    InstanceStop::apply(&stop("web", true), &mut job, &host).expect("stopped");
    assert_eq!(
        job.seen,
        [
            "step start the instance",
            "step stop the instance",
            "step stop the instance",
            "safe point",
            "step keep it off at boot",
        ]
    );
    assert_eq!(
        changes.calls(),
        [
            "incus start web",
            "incus stop web",
            "incus stop web",
            "incus unset boot.autostart web",
        ]
    );
}

#[test]
fn a_failed_stop_does_not_touch_the_boot_start() {
    let (host, changes) = host(Some(SystemErrorKind::Exited(Some(1))));
    let mut job = Recording::default();
    let error = InstanceStop::apply(&stop("web", true), &mut job, &host).expect_err("failed");
    assert!(error.message().contains("incus stop web"), "{error}");
    assert_eq!(changes.calls(), ["incus stop web"]);
}

#[test]
fn the_target_is_the_one_instance_and_it_changes() {
    let targets = InstanceStop::targets(&stop("web", true));
    assert_eq!(
        targets,
        [Target {
            resource: Resource::Instance(name("web")),
            access: Access::Changes,
        }]
    );
    assert_eq!(targets[0].resource.to_string(), "instance:web");
    assert_eq!(InstanceStart::targets(&start("web")), targets);
}

#[test]
fn the_input_is_the_name_and_a_bad_name_or_key_is_refused() {
    let read: StopInputResult = serde_json::from_value(json!({"instance": "web"}));
    let input = read.expect("an input");
    assert!(!input.keep_off);
    let written = serde_json::to_value(stop("web", true)).expect("a value");
    assert_eq!(written, json!({"instance": "web", "keep_off": true}));
    for bad in [
        json!({"instance": "bad name"}),
        json!({"instance": "-x"}),
        json!({"instance": "web", "force": true}),
        json!({}),
    ] {
        let refused: StopInputResult = serde_json::from_value(bad.clone());
        assert!(refused.is_err(), "{bad}");
    }
    let start_read: serde_json::Result<start::StartInput> =
        serde_json::from_value(json!({"instance": "web", "keep_off": true}));
    assert!(start_read.is_err());
}

type StopInputResult = serde_json::Result<stop::StopInput>;

#[test]
fn the_stop_plan_names_the_services_that_go_down_when_it_can() {
    let with_scripts = |scripts: FakeScripts| {
        Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        )
        .with_incus(Box::new(FakeIncus::with(vec![instance(
            "web",
            InstanceType::Container,
        )])))
    };
    let users = FakeScripts {
        instance_users: vec!["immich", "postgres"],
        ..FakeScripts::default()
    };
    let named = InstanceStop::plan(&stop("web", true), &with_scripts(users)).expect("a plan");
    assert_eq!(named.notes, ["Services that go down: immich, postgres"]);
    assert_eq!(named.steps, ["stop the instance", "keep it off at boot"]);
    let failing = FakeScripts {
        instance_users: vec!["immich"],
        failure: Some(SystemErrorKind::TimedOut),
        ..FakeScripts::default()
    };
    let unread = InstanceStop::plan(&stop("web", false), &with_scripts(failing)).expect("a plan");
    assert_eq!(unread.notes, Vec::<String>::new());
    let (host, _) = host(None);
    let started = InstanceStart::plan(&start("web"), &host).expect("a plan");
    assert_eq!(started.notes, Vec::<String>::new());
}

mod pools {
    use crate::ops::{FrontEnd, Requester, Role, find};
    use crate::system::fake::{FakeScripts, FakeStoragePools};
    use crate::system::{Host, StoragePool, SystemErrorKind};

    fn pool(
        name: &str,
        driver: &str,
        source: Option<&str>,
        space: Option<(i64, i64)>,
    ) -> StoragePool {
        StoragePool {
            name: name.to_string(),
            driver: driver.to_string(),
            source: source.map(str::to_string),
            total: space.map(|(_, total)| total),
            used: space.map(|(used, _)| used),
        }
    }

    fn lines(fake: FakeStoragePools) -> String {
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(FakeScripts::default()),
        )
        .with_storage_pools(Box::new(fake));
        let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
        let operation = find("instance pools").expect("the operation");
        operation
            .call(&requester, &serde_json::json!({}), &host)
            .expect("lines")
            .sys_lines()
            .to_string()
    }

    #[test]
    fn a_pool_has_its_kind_and_its_free_space() {
        let fake = FakeStoragePools {
            pools: vec![
                pool("default", "zfs", Some("fast/incus"), Some((40, 100))),
                pool("bulk1", "dir", Some("/bulk/data-01"), Some((1000, 4000))),
                pool("gone", "dir", None, None),
                pool("system", "dir", Some("/var/lib/incus"), Some((1, 2))),
            ],
            ..FakeStoragePools::default()
        };
        assert_eq!(
            lines(fake),
            "default\tzfs\tfast\t60\t100\tfast/incus\n\
             bulk1\tdir\tbulk\t3000\t4000\t/bulk/data-01\n\
             gone\tdir\tother\t-\t-\t-\n\
             system\tdir\tother\t1\t2\t/var/lib/incus\n"
        );
    }

    #[test]
    fn an_incus_that_does_not_answer_lists_no_pool() {
        let fake = FakeStoragePools {
            failure: Some(SystemErrorKind::NotFound),
            ..FakeStoragePools::default()
        };
        assert_eq!(lines(fake), "");
    }
}
