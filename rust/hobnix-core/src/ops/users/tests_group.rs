//! `users group-add` against the fake host.

use super::tests::{GROUPS, PEOPLE, controller, domain, group, host, local};
use super::tests_change::Steps;
use crate::ops::Change;
use crate::ops::users::UsersGroupAdd;
use crate::ops::users::change::NameInput;
use crate::system::fake::{FakeAccounts, FakeIncus};

fn input(name: &str) -> NameInput {
    NameInput {
        name: name.to_string(),
    }
}

fn local_accounts() -> FakeAccounts {
    local(FakeAccounts {
        scripts: "/s".to_string(),
        groups: vec![group("staff", "")],
        unix_groups: vec!["users".to_string()],
        ..FakeAccounts::default()
    })
}

#[test]
fn the_plan_has_the_lines_of_the_script_for_each_back_end() {
    let local_plan = <UsersGroupAdd as Change>::plan(
        &input("newgrp"),
        &host(local_accounts(), FakeIncus::default()),
    )
    .expect("plan");
    assert_eq!(local_plan.facts.heading, "new group newgrp");
    assert_eq!(local_plan.steps, ["create the group"]);
    assert_eq!(
        local_plan.notes,
        ["Give it access to shares in the Shares tab, and add members."]
    );
    assert_eq!(
        local_plan.facts.command,
        "bash /s/manage-users.sh --group-add newgrp"
    );
    let domain_plan =
        <UsersGroupAdd as Change>::plan(&input("New Group"), &domain(controller(PEOPLE, GROUPS)))
            .expect("plan");
    assert_eq!(
        domain_plan.steps,
        ["create the group on the domain controller"]
    );
}

#[test]
fn the_names_and_the_groups_that_exist_are_refused_with_the_words_of_the_script() {
    let local_host = host(local_accounts(), FakeIncus::default());
    let refused = |name: &str, host: &crate::system::Host| {
        <UsersGroupAdd as Change>::plan(&input(name), host)
            .expect_err("refused")
            .to_string()
    };
    assert!(
        refused("Newgrp", &local_host)
            .starts_with("Invalid group name 'Newgrp': lowercase letters")
    );
    assert_eq!(
        refused("staff", &local_host),
        "A group called 'staff' exists already."
    );
    assert_eq!(
        refused("users", &local_host),
        "A group called 'users' exists already."
    );
    assert!(<UsersGroupAdd as Change>::plan(&input(&"a".repeat(32)), &local_host).is_ok());
    assert!(refused(&"a".repeat(33), &local_host).starts_with("Invalid group name"));
    let domain_host = domain(controller(PEOPLE, GROUPS));
    assert_eq!(
        refused("New;Group", &domain_host),
        "Invalid group name 'New;Group': letters, digits, space, . _ -"
    );
    assert_eq!(
        refused("FAMILY", &domain_host),
        "A group called 'FAMILY' exists already."
    );
    assert!(<UsersGroupAdd as Change>::plan(&input(&"a".repeat(63)), &domain_host).is_ok());
    assert!(refused(&"a".repeat(64), &domain_host).starts_with("Invalid group name"));
}

#[test]
fn the_job_creates_the_group_on_the_back_end_that_holds_the_users() {
    let accounts = local_accounts();
    let probe = accounts.changes.clone();
    <UsersGroupAdd as Change>::apply(
        &input("newgrp"),
        &mut Steps::default(),
        &host(accounts, FakeIncus::default()),
    )
    .expect("apply");
    assert_eq!(probe.calls(), ["groupadd newgrp"]);
    let incus = controller(PEOPLE, GROUPS);
    let changes = incus.changes.clone();
    <UsersGroupAdd as Change>::apply(&input("New Group"), &mut Steps::default(), &domain(incus))
        .expect("apply");
    assert_eq!(changes.calls(), ["exec dc1 samba-tool group add New Group"]);
}
