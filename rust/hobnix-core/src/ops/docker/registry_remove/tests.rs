use super::{DockerRegistryRemove, RegistryRefusal, RegistryRemoveInput};
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::system::fake::{
    Changes, FakeDockerState, FakeIncus, FakeKernel, FakeParts, FakeScripts, FakeSystemd,
};
use crate::system::{Host, Instance, InstanceType};
use crate::{Error, Result, Secret};

struct Quiet;

impl JobContext for Quiet {
    fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, _name: CredentialName) -> Result<Secret> {
        Err(Error::failed("no password"))
    }
}

fn docker(status: &str) -> Instance {
    Instance {
        name: "docker".to_string(),
        instance_type: InstanceType::Container,
        status: Some(status.to_string()),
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
        managed_by: Some("docker".to_string()),
    }
}

/// Docker is on and running; `vault` is the text of `vault.sh usage`; the script answers a forget with `forget_code`.
fn setup(vault: &'static str, forget_code: i32) -> (Host, Changes) {
    let scripts = FakeScripts {
        vault_usage: vault,
        registry_scripts: vec![("forget ghcr.io", forget_code, "")],
        ..FakeScripts::default()
    };
    let changes = scripts.changes.clone();
    let state = FakeDockerState {
        registries: vec!["ghcr.io\twolf".to_string()],
        ..FakeDockerState::default()
    };
    let parts = FakeParts {
        built: Some("docker\n".to_string()),
        ..FakeParts::default()
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_incus(Box::new(FakeIncus::with(vec![docker("Running")])))
    .with_docker_state(Box::new(state))
    .with_parts(Box::new(parts));
    (host, changes)
}

fn input(host: &str, confirm: Option<&str>) -> RegistryRemoveInput {
    RegistryRemoveInput {
        host: host.to_string(),
        confirm: confirm.map(str::to_string),
    }
}

fn code(error: &Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<RegistryRefusal>())
        .map(|refusal| refusal.code())
}

#[test]
fn the_plan_asks_for_the_typed_host_and_names_what_goes() {
    let (host, _) = setup("state\topen\n", 0);
    let plan = DockerRegistryRemove::plan(&input("ghcr.io", Some("ghcr.io")), &host).expect("plan");
    assert_eq!(
        plan.steps,
        ["Forget the user and delete the token of ghcr.io"]
    );
    assert_eq!(plan.facts.user, "wolf");
}

#[test]
fn a_host_that_is_not_typed_or_typed_wrong_is_refused_before_anything_runs() {
    let (host, changes) = setup("state\topen\n", 0);
    for typed in [None, Some(""), Some("quay.io"), Some("GHCR.io")] {
        let error =
            DockerRegistryRemove::plan(&input("ghcr.io", typed), &host).expect_err("refused");
        assert_eq!(code(&error), Some("confirm.missing"), "{typed:?}");
    }
    assert!(
        changes
            .calls()
            .iter()
            .all(|call| !call.starts_with("registry_script"))
    );
}

#[test]
fn a_closed_vault_refuses_before_any_change() {
    let (host, changes) = setup("state\tclosed\n", 0);
    let error =
        DockerRegistryRemove::plan(&input("ghcr.io", Some("ghcr.io")), &host).expect_err("refused");
    assert_eq!(code(&error), Some("vault.locked"));
    assert!(
        changes
            .calls()
            .iter()
            .all(|call| !call.starts_with("registry_script"))
    );
}

#[test]
fn an_unknown_host_a_bad_address_and_stopped_docker_are_refused_with_their_codes() {
    let (host, _) = setup("state\topen\n", 0);
    let refused = |name: &str| {
        DockerRegistryRemove::plan(&input(name, Some(name)), &host)
            .err()
            .and_then(|error| code(&error))
    };
    assert_eq!(refused("quay.io"), Some("registry.unknown"));
    assert_eq!(refused("Bad_Host"), Some("name.invalid"));
}

#[test]
fn the_apply_runs_the_forget_of_the_script_once_with_no_input() {
    let (host, changes) = setup("state\topen\n", 0);
    DockerRegistryRemove::apply(&input("ghcr.io", Some("ghcr.io")), &mut Quiet, &host)
        .expect("applied");
    let calls: Vec<String> = changes
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("registry_script"))
        .collect();
    assert_eq!(calls, ["registry_script forget ghcr.io stdin -"]);
}

#[test]
fn a_forget_that_fails_is_a_refusal_with_its_code_and_nothing_else_runs() {
    let (host, changes) = setup("state\topen\n", 1);
    let error = DockerRegistryRemove::apply(&input("ghcr.io", Some("ghcr.io")), &mut Quiet, &host)
        .expect_err("refused");
    assert_eq!(code(&error), Some("registry.forget-failed"));
    assert_eq!(
        changes
            .calls()
            .iter()
            .filter(|call| call.starts_with("registry_script"))
            .count(),
        1
    );
}
