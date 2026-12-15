use crate::Result;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::Host;
use crate::system::fake::{FakeKernel, FakeMachine, FakeScripts, FakeSystemd};
use serde_json::json;
use std::collections::BTreeMap;

fn host(machine: FakeMachine) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(machine))
}

fn lines(machine: FakeMachine) -> Result<String> {
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("ssh-key list").expect("the operation");
    let answer = operation.call(&requester, &json!({}), &host(machine))?;
    Ok(answer.sys_lines().to_string())
}

fn machine(keys: &[&str], fingerprints: &[(&str, &str)], session: Option<&str>) -> FakeMachine {
    FakeMachine {
        ssh_keys: Some(keys.iter().map(|key| (*key).to_string()).collect()),
        fingerprints: fingerprints
            .iter()
            .map(|(key, fingerprint)| ((*key).to_string(), (*fingerprint).to_string()))
            .collect::<BTreeMap<_, _>>(),
        session: session.map(str::to_string),
        ..FakeMachine::default()
    }
}

#[test]
fn a_key_is_a_line_of_id_type_comment_and_session() {
    let key = "ssh-ed25519 AAAA key-a@pc";
    let found = lines(machine(&[key], &[(key, "SHA256:aaa")], None));
    assert_eq!(found.expect("lines"), "SHA256:aaa\ted25519\tkey-a@pc\tno\n");
}

#[test]
fn the_key_of_the_session_is_marked() {
    let (first, second) = ("ssh-ed25519 AAAA a@pc", "ssh-rsa BBBB b@pc");
    let found = lines(machine(
        &[first, second],
        &[(first, "SHA256:a"), (second, "SHA256:b")],
        Some("SHA256:b"),
    ));
    assert_eq!(
        found.expect("lines"),
        "SHA256:a\ted25519\ta@pc\tno\nSHA256:b\trsa\tb@pc\tyes\n"
    );
}

#[test]
fn a_key_without_a_comment_has_a_dash_and_a_comment_of_several_words_stays_whole() {
    let (first, second) = ("ssh-ed25519 AAAA", "ssh-rsa BBBB old rsa key");
    let found = lines(machine(
        &[first, second],
        &[(first, "SHA256:a"), (second, "SHA256:b")],
        None,
    ));
    assert_eq!(
        found.expect("lines"),
        "SHA256:a\ted25519\t-\tno\nSHA256:b\trsa\told rsa key\tno\n"
    );
}

#[test]
fn without_a_fingerprint_the_comment_is_the_id() {
    let key = "ecdsa-sha2-nistp256 CCCC me@pc";
    let found = lines(machine(&[key], &[], Some("me@pc")));
    assert_eq!(found.expect("lines"), "me@pc\tecdsa-nistp256\tme@pc\tyes\n");
}

#[test]
fn an_empty_line_is_skipped_and_an_empty_list_has_no_lines() {
    let key = "ssh-ed25519 AAAA a@pc";
    let found = lines(machine(&["", key], &[(key, "SHA256:a")], None));
    assert_eq!(found.expect("lines"), "SHA256:a\ted25519\ta@pc\tno\n");
    assert_eq!(lines(machine(&[], &[], None)).expect("lines"), "");
}

#[test]
fn a_file_without_the_list_is_refused() {
    let error = lines(FakeMachine::default()).expect_err("no list");
    assert!(error.to_string().contains("no sshKeys list"), "{error}");
}

#[test]
fn a_line_without_a_space_is_its_own_comment() {
    let found = lines(machine(&["garbage"], &[], None));
    assert_eq!(found.expect("lines"), "garbage\tgarbage\tgarbage\tno\n");
}
