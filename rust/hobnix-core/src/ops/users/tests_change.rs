//! `users lock`, `users unlock`, `users flush` and `users membership` against the fake host.

use super::tests::{GROUPS, PEOPLE, account, controller, domain, group, host, local};
use crate::Result;
use crate::Secret;
use crate::ops::users::{UsersFlush, UsersLock, UsersMembership, UsersUnlock};
use crate::ops::{CancelClass, Change, CredentialName, JobContext, NoInput};
use crate::system::UsersBackend;
use crate::system::fake::{FakeAccounts, FakeIncus};

#[derive(Default)]
pub(super) struct Steps(Vec<String>);

impl JobContext for Steps {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.0.push(text.to_string());
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        Err(crate::Error::refused(format!("no password {name}")))
    }
}

fn name_input(name: &str) -> super::change::NameInput {
    super::change::NameInput {
        name: name.to_string(),
    }
}

fn scripted(accounts: FakeAccounts) -> FakeAccounts {
    FakeAccounts {
        scripts: "/s".to_string(),
        ..accounts
    }
}

fn two_local() -> FakeAccounts {
    local(scripted(FakeAccounts {
        passdb: Some(vec![account("adminuser", true), account("anna", true)]),
        groups: vec![group("staff", "bob")],
        ..FakeAccounts::default()
    }))
}

#[test]
fn the_plan_of_a_lock_has_the_lines_of_the_script_and_the_command_of_its_words() {
    let host = host(two_local(), FakeIncus::default());
    let plan = <UsersLock as Change>::plan(&name_input("anna"), &host).expect("plan");
    assert_eq!(plan.facts.heading, "lock anna");
    assert_eq!(
        plan.steps,
        ["lock the account: it can't log in or open shares any more"]
    );
    assert_eq!(
        plan.notes,
        ["Connections that are already open stay until they are closed."]
    );
    assert_eq!(plan.facts.command, "bash /s/manage-users.sh --disable anna");
    let unlock = <UsersUnlock as Change>::plan(&name_input("anna"), &host).expect("plan");
    assert_eq!(unlock.steps, ["unlock the account: it can log in again"]);
    assert!(unlock.notes.is_empty());
    assert_eq!(
        unlock.facts.command,
        "bash /s/manage-users.sh --enable anna"
    );
}

#[test]
fn a_lock_is_refused_for_an_unknown_user_and_for_the_admin() {
    let host = host(two_local(), FakeIncus::default());
    let unknown = <UsersLock as Change>::plan(&name_input("nobody"), &host).expect_err("unknown");
    assert_eq!(unknown.to_string(), "No user called 'nobody'.");
    let admin = <UsersLock as Change>::plan(&name_input("adminuser"), &host).expect_err("admin");
    assert_eq!(
        admin.to_string(),
        "'adminuser' is the admin account; locking it would lock you out."
    );
    assert!(
        <UsersUnlock as Change>::plan(&name_input("adminuser"), &host).is_ok(),
        "an unlock has no such rule"
    );
}

#[test]
fn a_lock_in_a_domain_checks_the_directory_without_regard_to_case_and_keeps_administrator() {
    let incus = controller(PEOPLE, GROUPS);
    let host = domain(incus);
    assert!(<UsersLock as Change>::plan(&name_input("ANNA"), &host).is_ok());
    let administrator =
        <UsersLock as Change>::plan(&name_input("administrator"), &host).expect_err("kept");
    assert_eq!(
        administrator.to_string(),
        "locking Administrator would lock you out of the domain."
    );
}

#[test]
fn the_job_locks_on_the_back_end_that_holds_the_account() {
    let accounts = two_local();
    let probe = accounts.changes.clone();
    let host = host(accounts, FakeIncus::default());
    <UsersLock as Change>::apply(&name_input("anna"), &mut Steps::default(), &host).expect("apply");
    <UsersUnlock as Change>::apply(&name_input("anna"), &mut Steps::default(), &host)
        .expect("apply");
    assert_eq!(probe.calls(), ["lock anna", "unlock anna"]);
    let incus = controller(PEOPLE, GROUPS);
    let changes = incus.changes.clone();
    <UsersLock as Change>::apply(&name_input("anna"), &mut Steps::default(), &domain(incus))
        .expect("apply");
    assert_eq!(changes.calls(), ["exec dc1 samba-tool user disable anna"]);
}

#[test]
fn the_flush_has_its_plan_and_does_nothing_without_a_domain() {
    let accounts = two_local();
    let probe = accounts.changes.clone();
    let host = host(accounts, FakeIncus::default());
    let plan = <UsersFlush as Change>::plan(&NoInput, &host).expect("plan");
    assert_eq!(plan.facts.heading, "forget cached users");
    assert_eq!(
        plan.steps,
        ["the file server asks the domain controller again from now on"]
    );
    assert_eq!(plan.facts.command, "bash /s/manage-users.sh --flush");
    <UsersFlush as Change>::apply(&NoInput, &mut Steps::default(), &host).expect("apply");
    assert!(probe.calls().is_empty());
    let domain_accounts = FakeAccounts {
        backend: Some(UsersBackend::Domain),
        ..FakeAccounts::default()
    };
    let flushes = domain_accounts.changes.clone();
    <UsersFlush as Change>::apply(
        &NoInput,
        &mut Steps::default(),
        &super::tests::host(domain_accounts, controller(PEOPLE, GROUPS)),
    )
    .expect("apply");
    assert_eq!(flushes.calls(), ["flush"]);
}

fn membership(changes: &[&str]) -> super::change::MembershipInput {
    super::change::MembershipInput {
        name: "anna".to_string(),
        changes: changes.iter().map(|change| (*change).to_string()).collect(),
    }
}

#[test]
fn the_plan_of_a_membership_has_a_step_for_each_change_and_the_command_with_them() {
    let accounts = local(scripted(FakeAccounts {
        passdb: Some(vec![account("anna", true)]),
        groups: vec![group("staff", ""), group("kids", "")],
        ..FakeAccounts::default()
    }));
    let host = host(accounts, FakeIncus::default());
    let input = membership(&["anna:staff=add", "ANNA:Kids=remove"]);
    let plan = <UsersMembership as Change>::plan(&input, &host).expect("plan");
    assert_eq!(plan.facts.heading, "change the groups of anna");
    assert_eq!(plan.steps, ["add anna to staff", "take ANNA out of Kids"]);
    assert_eq!(plan.notes.len(), 1);
    assert_eq!(
        plan.facts.command,
        "bash /s/user-change.sh apply anna:staff=add ANNA:Kids=remove"
    );
}

#[test]
fn a_membership_is_refused_with_the_text_of_the_first_change_that_fails() {
    let accounts = local(scripted(FakeAccounts {
        passdb: Some(vec![account("anna", true)]),
        groups: vec![group("staff", "")],
        ..FakeAccounts::default()
    }));
    let host = host(accounts, FakeIncus::default());
    for (change, text) in [
        ("anna", "expected <user>:<group>=add|remove, got 'anna'"),
        (
            "anna:staff=maybe",
            "expected <user>:<group>=add|remove, got 'anna:staff=maybe'",
        ),
        ("bob:staff=add", "No user called 'bob'."),
        ("anna:nope=add", "No group called 'nope'."),
    ] {
        let error =
            <UsersMembership as Change>::plan(&membership(&[change]), &host).expect_err(change);
        assert_eq!(error.to_string(), text, "{change}");
    }
    let domain_host = domain(controller(PEOPLE, GROUPS));
    let users =
        <UsersMembership as Change>::plan(&membership(&["anna:Domain Users=add"]), &domain_host)
            .expect_err("domain users");
    assert_eq!(
        users.to_string(),
        "Every user is in Domain Users; that can't be changed here."
    );
    let admin = <UsersMembership as Change>::plan(
        &membership(&["Administrator:Domain Admins=remove"]),
        &domain_host,
    )
    .expect_err("admin");
    assert_eq!(
        admin.to_string(),
        "Administrator must stay in Domain Admins."
    );
}

#[test]
fn the_job_of_a_membership_applies_the_changes_in_order_and_flushes_a_domain() {
    let accounts = local(scripted(FakeAccounts {
        passdb: Some(vec![account("anna", true)]),
        groups: vec![group("staff", "")],
        ..FakeAccounts::default()
    }));
    let probe = accounts.changes.clone();
    <UsersMembership as Change>::apply(
        &membership(&["anna:staff=add", "anna:staff=remove"]),
        &mut Steps::default(),
        &host(accounts, FakeIncus::default()),
    )
    .expect("apply");
    assert_eq!(probe.calls(), ["add anna staff", "remove anna staff"]);
    let incus = controller(PEOPLE, GROUPS);
    let changes = incus.changes.clone();
    let domain_accounts = FakeAccounts {
        backend: Some(UsersBackend::Domain),
        ..FakeAccounts::default()
    };
    let flushes = domain_accounts.changes.clone();
    <UsersMembership as Change>::apply(
        &membership(&["anna:Family=add"]),
        &mut Steps::default(),
        &host(domain_accounts, incus),
    )
    .expect("apply");
    assert_eq!(
        changes.calls(),
        ["exec dc1 samba-tool group addmembers Family anna"]
    );
    assert_eq!(flushes.calls(), ["flush"]);
}
