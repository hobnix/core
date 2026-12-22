//! `dc state` against the fake host.

use crate::Result;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{
    FakeAccounts, FakeDc, FakeIncus, FakeKernel, FakeMachine, FakeScripts, FakeSystemd,
};
use crate::system::{Host, Instance, InstanceType};
use serde_json::json;

fn instance(name: &str) -> Instance {
    Instance {
        name: name.to_string(),
        instance_type: InstanceType::Container,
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

const SCRIPT: &str = "openssl x509 -in '/var/lib/samba/private/tls/cert.pem' -noout -subject -enddate -ext subjectAltName; openssl verify -CAfile '/var/lib/samba/private/tls/ca.pem' '/var/lib/samba/private/tls/cert.pem'";
const GOOD: &str = "subject=CN = dc1.ad.home.lan\nnotAfter=Dec 20 12:00:00 2026 GMT\nX509v3 Subject Alternative Name: \n    DNS:dc1.ad.home.lan, DNS:ad.home.lan\n/var/lib/samba/private/tls/cert.pem: OK\n";

fn host(dc: FakeDc, incus: FakeIncus, machine: FakeMachine) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_dc(Box::new(dc))
    .with_incus(Box::new(incus))
    .with_machine(Box::new(machine))
    .with_accounts(Box::new(FakeAccounts::default()))
}

fn with_realm() -> FakeDc {
    FakeDc {
        realm: Some("AD.Home.LAN".to_string()),
        now: 1_797_768_000 - 5 * 86_400 - 100,
        ..FakeDc::default()
    }
}

fn controller(output: Option<&str>) -> FakeIncus {
    let mut incus = FakeIncus::with(vec![instance("dc1")]);
    if let Some(text) = output {
        incus
            .exec_answers
            .insert(format!("dc1 sh -c {SCRIPT}"), text.to_string());
    }
    incus
}

fn answer(host: &Host) -> Result<String> {
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    find("dc state")
        .expect("the operation")
        .call(&requester, &json!({}), host)
        .map(|answer| answer.sys_lines().to_string())
}

#[test]
fn a_good_certificate_has_its_subject_names_end_days_and_check() {
    let dc = FakeDc {
        ca_end: Some("Dec 20 12:00:00 2036 GMT".to_string()),
        ..with_realm()
    };
    let found = answer(&host(dc, controller(Some(GOOD)), FakeMachine::default())).expect("lines");
    assert_eq!(
        found,
        "ca\tyes\nca_until\tDec 20 12:00:00 2036 GMT\ndc\tdc1\ncert\tok\nsubject\tCN = dc1.ad.home.lan\nnames\tdc1.ad.home.lan ad.home.lan\nvalid_until\tDec 20 12:00:00 2026 GMT\ndays_left\t5\nchecked\tyes\n"
    );
}

#[test]
fn without_a_ca_or_a_check_the_lines_say_no_and_a_past_date_counts_backwards() {
    let dc = FakeDc {
        now: 1_797_768_000 + 3 * 86_400 + 5,
        ..with_realm()
    };
    let text = GOOD.replace(": OK", ": failed");
    let found = answer(&host(dc, controller(Some(&text)), FakeMachine::default())).expect("lines");
    assert!(found.starts_with("ca\tno\ndc\tdc1\ncert\tok\n"), "{found}");
    assert!(found.contains("days_left\t-3\nchecked\tno\n"), "{found}");
}

#[test]
fn a_controller_that_is_not_there_has_no_certificate_and_one_that_cannot_be_read_says_so() {
    let none = answer(&host(
        with_realm(),
        FakeIncus::default(),
        FakeMachine::default(),
    ))
    .expect("lines");
    assert_eq!(none, "ca\tno\ndc\tdc1\ncert\tnone\n");
    let unreadable = answer(&host(
        with_realm(),
        controller(None),
        FakeMachine::default(),
    ))
    .expect("lines");
    assert_eq!(unreadable, "ca\tno\ndc\tdc1\ncert\tunreadable\n");
}

#[test]
fn the_realm_is_the_override_or_the_realm_of_machine_toml_and_without_one_the_read_is_refused() {
    let machine = FakeMachine {
        current: Some("adDomain = { realm = \"AD.HOME.LAN\", workgroup = \"AD\" }\n".to_string()),
        ..FakeMachine::default()
    };
    assert!(answer(&host(FakeDc::default(), controller(None), machine)).is_ok());
    let refused = answer(&host(
        FakeDc::default(),
        controller(None),
        FakeMachine::default(),
    ))
    .expect_err("no domain");
    assert!(
        refused
            .to_string()
            .starts_with("This server has no domain (adDomain in machine.toml)."),
        "{refused}"
    );
}
