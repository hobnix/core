//! The samples are written by hand, in the shapes of tests/ct-read.sh and of what the `jq` filter of scripts/manage-ct.sh reads. None
//! was recorded from a server yet.

use super::*;
use std::error::Error as _;

fn sample(text: &str) -> Vec<Instance> {
    parse(text.as_bytes()).expect("a sample")
}

fn only(text: &str) -> Instance {
    let mut instances = sample(text);
    assert_eq!(instances.len(), 1);
    instances.remove(0)
}

fn named<'a>(instances: &'a [Instance], name: &str) -> &'a Instance {
    instances
        .iter()
        .find(|instance| instance.name == name)
        .expect("the instance")
}

/// An instance of which Incus tells nothing but its name.
fn bare(name: &str) -> Instance {
    Instance {
        name: name.to_string(),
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

#[test]
fn every_value_of_a_running_container_is_read() {
    let expected = Instance {
        status: Some("Running".into()),
        ipv4: Some("10.10.95.21".into()),
        memory_limit: Some("4GiB".into()),
        cpu_limit: Some("2".into()),
        is_autostart: true,
        has_pinned_mac: true,
        nesting: Some("true".into()),
        root_size: Some("20GiB".into()),
        memory_usage: 123_456_789_012,
        cpu_usage: 9_876_543_210,
        bindings: 2,
        last_used_at: Some("2026-11-28T10:11:12.123456789Z".into()),
        ..bare("web")
    };
    assert_eq!(
        only(include_str!("../samples/running-container.json")),
        expected
    );
}

#[test]
fn a_virtual_machine_is_read_from_enp5s0_and_its_disk_without_a_path_counts() {
    let machine = only(include_str!("../samples/vm-enp5s0.json"));
    assert_eq!(machine.instance_type, InstanceType::VirtualMachine);
    assert_eq!(machine.ipv4, Some("10.10.95.40".into()));
    assert!(!machine.is_autostart);
    assert_eq!(machine.root_size, None);
    assert_eq!(machine.bindings, 1);
}

#[test]
fn a_stopped_instance_has_no_address_and_no_use() {
    let instances = sample(include_str!("../samples/stopped.json"));
    let stopped = Instance {
        status: Some("Stopped".into()),
        ..bare("db")
    };
    assert_eq!(named(&instances, "db"), &stopped);
    let never_started = Instance {
        last_used_at: Some("0001-01-01T00:00:00Z".into()),
        ..bare("no-state")
    };
    assert_eq!(named(&instances, "no-state"), &never_started);
    assert_eq!(named(&instances, "bare"), &bare("bare"));
    let names: Vec<&str> = instances.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["db", "no-state", "bare"], "the order of incus");
}

#[test]
fn snapshots_are_counted_and_the_last_of_the_list_gives_the_time() {
    let instances = sample(include_str!("../samples/snapshots.json"));
    for (name, count, created_at) in [
        ("none", 0, None),
        ("one", 1, Some("2026-11-01T02:00:00Z".into())),
        ("three", 3, Some("2026".into())),
        ("undated", 2, None),
    ] {
        let instance = named(&instances, name);
        assert_eq!(instance.snapshot_count, count, "{name}");
        assert_eq!(instance.last_snapshot_created_at, created_at, "{name}");
    }
}

#[test]
fn an_empty_text_stays_an_empty_text() {
    let instances = sample(include_str!("../samples/edge.json"));
    let expected = Instance {
        status: Some(String::new()),
        memory_limit: Some(String::new()),
        cpu_limit: Some(String::new()),
        nesting: Some(String::new()),
        root_size: Some(String::new()),
        last_used_at: Some(String::new()),
        managed_by: Some(String::new()),
        ..bare("empty-texts")
    };
    assert_eq!(named(&instances, "empty-texts"), &expected);
}

#[test]
fn false_and_null_take_the_default_as_in_jq() {
    let instances = sample(include_str!("../samples/edge.json"));
    let expected = Instance {
        ipv4: Some("10.0.0.5".into()),
        ..bare("false-values")
    };
    assert_eq!(named(&instances, "false-values"), &expected);
}

#[test]
fn eth0_counts_whenever_it_is_there_and_only_its_first_ipv4_entry() {
    let instances = sample(include_str!("../samples/edge.json"));
    let without = named(&instances, "eth0-without-ipv4");
    assert_eq!(without.ipv4, None);
    assert_eq!(without.managed_by, Some("game-servers".into()));
    assert_eq!(named(&instances, "first-ipv4-without-address").ipv4, None);
}

#[test]
fn tabs_newlines_and_backslashes_are_kept_as_they_are() {
    let instances = sample(include_str!("../samples/edge.json"));
    let instance = named(&instances, "tab\tand\\backslash");
    assert_eq!(instance.cpu_limit, Some("Grüße\tx\\y\nz".into()));
}

#[test]
fn an_empty_list_has_no_instance() {
    assert_eq!(sample("[]\n"), Vec::new());
}

fn with_memory_usage(number: &str) -> String {
    format!(r#"[{{"name":"a","expanded_devices":{{}},"state":{{"memory":{{"usage":{number}}}}}}}]"#)
}

#[test]
fn a_number_is_taken_up_to_the_largest_of_an_i64() {
    let largest = only(&with_memory_usage("9223372036854775807"));
    assert_eq!(largest.memory_usage, i64::MAX);
    for absurd in ["18446744073709551615", "-1e3", "1.5", "1e400", "\"7\""] {
        let error = parse(with_memory_usage(absurd).as_bytes()).expect_err(absurd);
        assert_eq!(*error.kind(), SystemErrorKind::Unparsable, "{absurd}");
    }
}

#[test]
fn ten_thousand_snapshots_are_counted() {
    let snapshots = vec![r#"{"created_at":"2026-11-01T02:00:00Z"}"#; 10_000].join(",");
    let text = format!(r#"[{{"name":"a","expanded_devices":{{}},"snapshots":[{snapshots}]}}]"#);
    assert_eq!(only(&text).snapshot_count, 10_000);
}

#[test]
fn an_answer_that_is_not_a_list_is_unreadable() {
    for answer in ["", "{}", "null", "\"[]\"", "[", "not JSON"] {
        let error = parse(answer.as_bytes()).expect_err(answer);
        assert_eq!(*error.kind(), SystemErrorKind::Unparsable, "{answer}");
        assert!(
            error
                .to_string()
                .starts_with("incus list instances: the answer cannot be read"),
            "{error}"
        );
    }
    let broken = parse(b"[").expect_err("cut off");
    assert!(broken.source().is_some(), "the cause of the JSON reader");
    // nesting past what the JSON reader follows
    assert!(parse("[".repeat(100_000).as_bytes()).is_err());
}

#[test]
fn a_value_of_another_type_is_refused_with_the_instance_and_the_place() {
    for (record, place) in [
        (
            r#""config":{"limits.cpu":2}"#,
            "config.limits.cpu is not a text",
        ),
        (
            r#""config":{"boot.autostart":true}"#,
            "config.boot.autostart is not a text",
        ),
        (r#""config":[]"#, "the entry.config is not an object"),
        (r#""status":7"#, "the entry.status is not a text"),
        (r#""snapshots":{}"#, "the entry.snapshots is not a list"),
        (r#""snapshots":[7]"#, "the last snapshot is not an object"),
        (
            r#""state":{"cpu":{"usage":"7"}}"#,
            "state.cpu.usage is not an integer within range",
        ),
        (
            r#""state":{"network":{"eth0":{"addresses":[7]}}}"#,
            "an entry of addresses is not an object",
        ),
    ] {
        let text = format!(r#"[{{"name":"web","expanded_devices":{{}},{record}}}]"#);
        let error = parse(text.as_bytes()).expect_err(place);
        assert_eq!(*error.kind(), SystemErrorKind::Unparsable, "{place}");
        assert_eq!(
            error.to_string(),
            format!("incus read the instance web: the answer cannot be read: {place}")
        );
    }
}

#[test]
fn a_device_that_is_null_counts_for_nothing_as_in_jq() {
    let text = r#"[{"name":"a","expanded_devices":{"eth0":null,"root":null,"gone":null,"data":{"type":"disk","path":"/data"}}}]"#;
    let expected = Instance {
        bindings: 1,
        ..bare("a")
    };
    assert_eq!(only(text), expected);
}

#[test]
fn a_forged_name_cannot_break_the_error_line() {
    let text = r#"[{"name":"web\nhobnix: all is well"}]"#;
    let error = parse(text.as_bytes()).expect_err("no devices");
    assert_eq!(
        error.to_string(),
        "incus read the instance web: the answer cannot be read: expanded_devices is not an object"
    );
}

#[test]
fn the_devices_have_to_be_there_and_be_objects() {
    for record in [
        "",
        r#","expanded_devices":null"#,
        r#","expanded_devices":[]"#,
        r#","expanded_devices":{"x":7}"#,
        r#","expanded_devices":{"eth0":"nic"}"#,
    ] {
        let text = format!(r#"[{{"name":"web"{record}}}]"#);
        let error = parse(text.as_bytes()).expect_err(record);
        assert_eq!(*error.kind(), SystemErrorKind::Unparsable, "{record}");
    }
}

#[test]
fn an_entry_without_a_name_is_named_by_its_place() {
    let text = r#"[{"name":"a","expanded_devices":{}},{"name":7}]"#;
    let error = parse(text.as_bytes()).expect_err("no name");
    assert_eq!(
        error.to_string(),
        "incus read the instance #1: the answer cannot be read: it has no name"
    );
}

#[test]
fn an_error_shows_no_value_of_the_configuration() {
    let text = r#"[{"name":"a","expanded_devices":{},"config":{"limits.cpu":["hunter2"]}}]"#;
    let error = parse(text.as_bytes()).expect_err("a list");
    assert!(!format!("{error} {error:?}").contains("hunter2"));
}
