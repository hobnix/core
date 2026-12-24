//! `instance profiles` and `instance snapshots` against the fake reader of Incus.

use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{FakeIncusReads, FakeScripts};
use crate::system::{Host, Profile, ProfileNic, Snapshot, SystemErrorKind};
use serde_json::{Value, json};

fn answer(fake: FakeIncusReads, operation: &str, input: &Value) -> crate::Result<String> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_incus_reads(Box::new(fake));
    let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
    let operation = find(operation).expect("the operation");
    Ok(operation
        .call(&requester, input, &host)?
        .sys_lines()
        .to_string())
}

fn profile(name: &str, description: Option<&str>, nic: Option<(&str, &str)>) -> Profile {
    let side = |text: &str| (!text.is_empty()).then(|| text.to_string());
    Profile {
        name: name.to_string(),
        description: description.map(str::to_string),
        nic: nic.map(|(network, parent)| ProfileNic {
            network: side(network),
            parent: side(parent),
        }),
    }
}

#[test]
fn a_profile_with_a_card_is_a_line_with_the_network_else_the_parent_else_a_dash() {
    let fake = FakeIncusReads {
        profiles: vec![
            profile("a", Some("Default"), Some(("incusbr0", "x"))),
            profile("b", Some("IoT\tnet\nwork"), Some(("", "br20"))),
            profile("c", None, Some(("", ""))),
            profile("d", Some("disk only"), None),
            profile("e", Some("back\\slash"), Some(("n", ""))),
        ],
        ..FakeIncusReads::default()
    };
    let text = answer(fake, "instance profiles", &json!({})).expect("lines");
    assert_eq!(
        text,
        "a\tincusbr0\tDefault\nb\tbr20\tIoT net work\nc\t-\t-\ne\tn\tback\\\\slash\n"
    );
}

#[test]
fn a_profile_list_that_fails_is_an_error_so_that_the_script_runs() {
    let fake = FakeIncusReads {
        failure: Some(SystemErrorKind::TimedOut),
        ..FakeIncusReads::default()
    };
    assert!(answer(fake, "instance profiles", &json!({})).is_err());
}

fn snapshot(name: &str, created_at: &str) -> Snapshot {
    Snapshot {
        name: name.to_string(),
        created_at: created_at.to_string(),
    }
}

#[test]
fn a_snapshot_is_its_last_name_part_and_the_minute_it_was_made() {
    let mut fake = FakeIncusReads::default();
    fake.snapshots.insert(
        "web".to_string(),
        vec![
            snapshot("web/manual-1", "2026-12-01T10:00:12.5+01:00"),
            snapshot("auto", "2026-12-02T03:15:00Z"),
            snapshot("short", "x"),
        ],
    );
    let text = answer(fake, "instance snapshots", &json!({"instance": "web"})).expect("lines");
    assert_eq!(
        text,
        "manual-1\t2026-12-01 10:00\nauto\t2026-12-02 03:15\nshort\tx\n"
    );
}

#[test]
fn an_instance_that_does_not_exist_or_is_no_name_is_an_error_and_asks_nothing() {
    let fake = FakeIncusReads::default();
    assert!(
        answer(
            fake.clone(),
            "instance snapshots",
            &json!({"instance": "ghost"})
        )
        .is_err()
    );
    for wrong in ["../x", "Bad Name", ""] {
        assert!(
            answer(
                fake.clone(),
                "instance snapshots",
                &json!({"instance": wrong})
            )
            .is_err(),
            "{wrong}"
        );
    }
}
