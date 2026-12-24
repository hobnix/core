use super::status::status as read_status;
use crate::system::Host;
use crate::system::Instance;
use crate::system::InstanceType;
use crate::system::fake::{FakeDockerState, FakeIncus};

fn docker(owner: Option<&str>, status: &str, ipv4: Option<&str>) -> Instance {
    Instance {
        name: "docker".to_string(),
        instance_type: InstanceType::Container,
        status: Some(status.to_string()),
        ipv4: ipv4.map(str::to_string),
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
        managed_by: owner.map(str::to_string),
    }
}

fn host(incus: FakeIncus) -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_incus(Box::new(incus))
    .with_docker_state(Box::new(FakeDockerState::default()))
}

#[test]
fn without_an_instance_everything_is_off() {
    let rows = read_status(&host(FakeIncus::default())).expect("rows");
    assert_eq!(
        rows,
        "state\toff\ninstance\t-\nowned\tno\nrunning\tno\nmanager\t-\nsize\tm\nmemory\t4096\ncpus\t4\nchildren\t0\naddress\t-\nmapped\t-\n"
    );
}

#[test]
fn a_running_container_of_the_capability_has_an_address_and_a_mapped_user() {
    let mut incus = FakeIncus::with(vec![docker(Some("docker"), "Running", Some("10.0.0.5"))]);
    incus.config.insert(
        "docker raw.idmap".to_string(),
        "uid 1000 1001\ngid 100 100\n".to_string(),
    );
    let rows = read_status(&host(incus)).expect("rows");
    assert!(rows.contains("owned\tyes\nrunning\tyes\n"));
    assert!(rows.ends_with("address\t10.0.0.5\nmapped\t1001:100\n"));
}

#[test]
fn a_container_of_someone_else_is_not_ours() {
    let incus = FakeIncus::with(vec![docker(Some("other"), "Running", Some("10.0.0.5"))]);
    let rows = read_status(&host(incus)).expect("rows");
    assert!(rows.contains("instance\tdocker\nowned\tno\nrunning\tno\n"));
    assert!(rows.ends_with("address\t-\nmapped\t-\n"));
}

#[test]
fn a_map_needs_both_lines() {
    let mut incus = FakeIncus::with(vec![docker(Some("docker"), "Stopped", None)]);
    incus.config.insert(
        "docker raw.idmap".to_string(),
        "uid 1000 1001\n".to_string(),
    );
    let rows = read_status(&host(incus)).expect("rows");
    assert!(rows.ends_with("mapped\t-\n"));
}
