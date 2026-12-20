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
        has_key_tool: true,
        current: Some(file_with(keys)),
        ..FakeMachine::default()
    }
}

/// A machine.toml with these keys, a comment above them and an option below.
fn file_with(keys: &[&str]) -> String {
    let lines: Vec<String> = keys.iter().map(|key| format!("  \"{key}\",\n")).collect();
    format!(
        "hostName = \"h\"\n# the keys\nsshKeys = [\n{}]\nnic = \"x\"\n",
        lines.concat()
    )
}

/// The keys the change wrote, None when it wrote nothing.
fn written_keys(machine: &FakeMachine) -> Option<Vec<String>> {
    let text = machine.written.lock().ok()?.clone()?;
    let table: toml::Table = text.parse().ok()?;
    let list = table.get("sshKeys")?.as_array()?;
    list.iter()
        .map(|key| key.as_str().map(str::to_string))
        .collect()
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

// ---- ssh-key add and ssh-key remove

use super::{KeyRefusal, add, remove};
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::{Error, Secret};
use std::error::Error as _;

const KEY_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAA a@pc";
const KEY_B: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAAAAAAAAA b@pc";
const KEY_NEW: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBB new@pc";

/// A machine with `KEY_A` and `KEY_B`, a key tool that knows them and the new key.
fn two_keys(session: Option<&str>) -> FakeMachine {
    let mut machine = machine(
        &[KEY_A, KEY_B],
        &[
            (KEY_A, "SHA256:a"),
            (KEY_B, "SHA256:b"),
            (KEY_NEW, "SHA256:new"),
        ],
        session,
    );
    machine.has_key_tool = true;
    machine
}

fn code_of(error: &Error) -> Option<&'static str> {
    error
        .source()
        .and_then(|cause| cause.downcast_ref::<KeyRefusal>())
        .map(|refusal| refusal.code())
}

#[derive(Default)]
struct Steps(Vec<String>);

impl JobContext for Steps {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.0.push(text.to_string());
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        Err(Error::refused(format!("no password {name}")))
    }
}

fn add_input(key: &str) -> add::AddInput {
    add::AddInput {
        key: key.to_string(),
    }
}

fn remove_input(id: &str) -> remove::RemoveInput {
    remove::RemoveInput { id: id.to_string() }
}

#[test]
fn the_plan_of_an_add_says_what_and_where_and_asks_for_no_word() {
    let plan =
        <add::SshKeyAdd as Change>::plan(&add_input(KEY_NEW), &host(two_keys(None))).expect("plan");
    assert_eq!(plan.facts.heading, "allow the SSH key new@pc");
    assert_eq!(
        plan.steps,
        [
            "add the key (ed25519, SHA256:new) to sshKeys in machine.toml; the old file is kept in /var/lib/hs/machine.toml.before-ssh-key"
        ]
    );
    assert_eq!(
        plan.notes,
        [
            "This takes effect with hs rebuild. A rebuild takes several minutes; none has been timed on this server yet.",
            "This only changes machine.toml."
        ]
    );
    assert_eq!(plan.confirm, None);
}

#[test]
fn the_last_rebuild_time_is_rounded_up_to_minutes() {
    let mut machine = two_keys(None);
    machine.seconds = Some("61".to_string());
    let plan = <add::SshKeyAdd as Change>::plan(&add_input(KEY_NEW), &host(machine)).expect("plan");
    assert_eq!(
        plan.notes.first().map(String::as_str),
        Some("This takes effect with hs rebuild. The last rebuild took about 2 min.")
    );
}

#[test]
fn an_add_refuses_what_the_shell_refuses_with_its_codes() {
    let long = format!("ssh-ed25519 {}", "A".repeat(900));
    let cases = [
        (long.as_str(), "ssh.too-long"),
        (
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAA a\n",
            "ssh.not-one-line",
        ),
        ("hello world", "ssh.not-public-key"),
        (
            "command=\"x\" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAA x",
            "ssh.not-public-key",
        ),
        (
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIZZZZZZZZZZZZ unknown@pc",
            "ssh.key-invalid",
        ),
        (KEY_A, "ssh.key-listed"),
    ];
    for (key, code) in cases {
        let error = <add::SshKeyAdd as Change>::plan(&add_input(key), &host(two_keys(None)))
            .expect_err(key);
        assert_eq!(code_of(&error), Some(code), "{key}");
    }
}

#[test]
fn without_a_key_tool_the_fingerprint_is_a_question_mark() {
    let mut machine = two_keys(None);
    machine.has_key_tool = false;
    let plan = <add::SshKeyAdd as Change>::plan(&add_input(KEY_NEW), &host(machine)).expect("plan");
    assert!(
        plan.steps.iter().any(|step| step.contains("(ed25519, ?)")),
        "{:?}",
        plan.steps
    );
}

#[test]
fn an_add_writes_the_old_keys_and_the_new_one() {
    let machine = two_keys(None);
    let probe = machine.clone();
    let mut job = Steps::default();
    <add::SshKeyAdd as Change>::apply(
        &add_input(&format!("  {KEY_NEW}  ")),
        &mut job,
        &host(machine),
    )
    .expect("apply");
    assert_eq!(
        written_keys(&probe),
        Some(vec![
            KEY_A.to_string(),
            KEY_B.to_string(),
            KEY_NEW.to_string()
        ])
    );
    assert_eq!(probe.copies.lock().expect("copies").as_slice(), ["ssh-key"]);
    assert_eq!(job.0, ["add the key to machine.toml"]);
}

#[test]
fn an_add_of_a_listed_key_writes_nothing() {
    let machine = two_keys(None);
    let probe = machine.clone();
    <add::SshKeyAdd as Change>::apply(&add_input(KEY_A), &mut Steps::default(), &host(machine))
        .expect("apply");
    assert_eq!(written_keys(&probe), None);
}

#[test]
fn the_plan_of_a_remove_asks_for_the_word_and_warns() {
    let plan =
        <remove::SshKeyRemove as Change>::plan(&remove_input("SHA256:b"), &host(two_keys(None)))
            .expect("plan");
    assert_eq!(plan.confirm.as_deref(), Some("remove"));
    assert_eq!(plan.facts.heading, "remove the SSH key b@pc");
    assert_eq!(
        plan.facts.danger,
        "Whoever has the private key of 'b@pc' (rsa) can no longer log in as adminuser once the server is rebuilt. Make sure you can still get in with another key."
    );
    assert_eq!(
        plan.steps,
        [
            "take the key (rsa, SHA256:b) out of sshKeys in machine.toml; the old file is kept in /var/lib/hs/machine.toml.before-ssh-key"
        ]
    );
}

#[test]
fn a_remove_refuses_an_unknown_id_the_last_key_and_the_key_of_the_session() {
    let unknown =
        <remove::SshKeyRemove as Change>::plan(&remove_input("SHA256:nope"), &host(two_keys(None)))
            .expect_err("unknown");
    assert_eq!(code_of(&unknown), Some("ssh.key-unknown"));
    let session = <remove::SshKeyRemove as Change>::plan(
        &remove_input("SHA256:b"),
        &host(two_keys(Some("SHA256:b"))),
    )
    .expect_err("session");
    assert_eq!(code_of(&session), Some("ssh.session-key"));
    let mut single = machine(&[KEY_A], &[(KEY_A, "SHA256:a")], None);
    single.has_key_tool = true;
    let last = <remove::SshKeyRemove as Change>::plan(&remove_input("SHA256:a"), &host(single))
        .expect_err("last");
    assert_eq!(code_of(&last), Some("ssh.last-key"));
}

#[test]
fn a_remove_writes_the_other_keys_and_matches_by_comment_or_short_fingerprint_too() {
    for id in ["SHA256:b", "b", "b@pc"] {
        let machine = two_keys(None);
        let probe = machine.clone();
        <remove::SshKeyRemove as Change>::apply(
            &remove_input(id),
            &mut Steps::default(),
            &host(machine),
        )
        .expect("apply");
        assert_eq!(written_keys(&probe), Some(vec![KEY_A.to_string()]), "{id}");
    }
}

#[test]
fn a_remove_in_the_job_still_keeps_the_last_key_and_the_session_key() {
    let single = {
        let mut machine = machine(&[KEY_A], &[(KEY_A, "SHA256:a")], None);
        machine.has_key_tool = true;
        machine
    };
    let last = <remove::SshKeyRemove as Change>::apply(
        &remove_input("SHA256:a"),
        &mut Steps::default(),
        &host(single),
    )
    .expect_err("last");
    assert_eq!(code_of(&last), Some("ssh.last-key"));
    let session = <remove::SshKeyRemove as Change>::apply(
        &remove_input("SHA256:b"),
        &mut Steps::default(),
        &host(two_keys(Some("SHA256:b"))),
    )
    .expect_err("session");
    assert_eq!(code_of(&session), Some("ssh.session-key"));
}
