use super::*;
use crate::Error;
use crate::system::SystemErrorKind;
use crate::system::fake::{FakeIncus, FakeKernel, FakeScripts, FakeSystemd};

/// An instance for which Incus gives no value at all.
fn bare() -> Instance {
    Instance {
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
    }
}

fn columns_of(instance: &Instance) -> Vec<String> {
    let text = line(instance);
    let row = text.strip_suffix('\n').expect("a line");
    row.split('\t').map(str::to_string).collect()
}

fn column(instance: &Instance, position: usize) -> String {
    columns_of(instance).swap_remove(position)
}

fn host(incus: FakeIncus) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_incus(Box::new(incus))
}

#[test]
fn an_instance_without_values_has_a_dash_or_a_default_in_each_column() {
    assert_eq!(
        line(&bare()),
        "web\tct\t\t-\t-\t-\tfalse\tno\tfalse\t-\t0\t-\t0\t0\t0\t-\t-\n"
    );
}

#[test]
fn every_value_has_its_column() {
    let instance = Instance {
        instance_type: InstanceType::VirtualMachine,
        status: Some("Running".to_string()),
        ipv4: Some("10.0.0.2".to_string()),
        memory_limit: Some("4GiB".to_string()),
        cpu_limit: Some("2".to_string()),
        is_autostart: true,
        has_pinned_mac: true,
        nesting: Some("true".to_string()),
        root_size: Some("20GiB".to_string()),
        snapshot_count: 3,
        last_snapshot_created_at: Some("2026-11-20T01:02:03Z".to_string()),
        memory_usage: 123_456_789_012,
        cpu_usage: i64::MAX,
        bindings: 2,
        last_used_at: Some("2026-11-28T10:11:12.123456789Z".to_string()),
        managed_by: Some("game-servers".to_string()),
        ..bare()
    };
    assert_eq!(
        columns_of(&instance),
        [
            "web",
            "vm",
            "Running",
            "10.0.0.2",
            "4GiB",
            "2",
            "true",
            "yes",
            "true",
            "20GiB",
            "3",
            "2026-11-20",
            "123456789012",
            "9223372036854775807",
            "2",
            "2026-11-28 10:11:12",
            "game-servers"
        ]
    );
}

#[test]
fn an_empty_memory_limit_stays_an_empty_field() {
    let instance = Instance {
        memory_limit: Some(String::new()),
        ..bare()
    };
    assert_eq!(column(&instance, 4), "");
}

#[test]
fn an_empty_owner_is_a_dash() {
    let instance = Instance {
        managed_by: Some(String::new()),
        ..bare()
    };
    assert_eq!(column(&instance, 16), "-");
}

#[test]
fn last_start_of_a_never_started_instance_is_a_dash() {
    for never in ["", "0001-01-01T00:00:00Z"] {
        assert_eq!(last_start(Some(never)), "-", "{never:?}");
    }
    assert_eq!(last_start(None), "-");
}

#[test]
fn the_last_snapshot_is_cut_to_ten_characters_not_bytes() {
    for (created_at, shown) in [("Grüße-und-mehr", "Grüße-und-"), ("2026", "2026"), ("", "")] {
        let instance = Instance {
            last_snapshot_created_at: Some(created_at.to_string()),
            ..bare()
        };
        assert_eq!(column(&instance, 11), shown);
    }
}

#[test]
fn a_tab_in_a_value_is_written_as_backslash_t() {
    assert_eq!(escape("a\tb\nc\rd\\e\0 ü"), "a\\tb\\nc\\rd\\\\e\\0 ü");
    let instance = Instance {
        cpu_limit: Some("1\t2".to_string()),
        ..bare()
    };
    assert_eq!(column(&instance, 5), "1\\t2");
}

#[test]
fn there_is_one_line_for_each_instance_and_none_for_none() {
    let two = InstanceRows(vec![bare(), bare()]).sys_lines();
    assert_eq!(two, line(&bare()).repeat(2));
    assert_eq!(InstanceRows(Vec::new()).sys_lines(), "");
}

#[test]
fn read_lists_the_instances_of_incus() {
    let rows = InstanceList::read(&NoInput, &host(FakeIncus::with(vec![bare()])));
    assert_eq!(rows.expect("the rows").sys_lines(), line(&bare()));
}

#[test]
fn read_maps_incus_errors() {
    let cases = [SystemErrorKind::NotFound, SystemErrorKind::TimedOut];
    let errors = cases.map(|kind| {
        InstanceList::read(&NoInput, &host(FakeIncus::failing(kind)))
            .err()
            .expect("told to fail")
    });
    let [missing, failed] = errors;
    assert!(matches!(missing, Error::Missing(_)), "{missing:?}");
    assert!(matches!(failed, Error::Failed(_)), "{failed:?}");
    assert_eq!(failed.message(), "incus list instances: timed out");
}

#[test]
fn instance_list_reads_only_instances() {
    let all_instances = Target {
        resource: Resource::Instances,
        access: Access::Reads,
    };
    assert_eq!(InstanceList::targets(&NoInput), [all_instances]);
}
