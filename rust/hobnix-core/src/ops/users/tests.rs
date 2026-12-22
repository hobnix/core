//! `users list` and `users groups` against the fake host: the local back end, the domain back end and the habits of the awk program.

use crate::Result;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{
    FakeAccounts, FakeIncus, FakeKernel, FakeMachine, FakeScripts, FakeSystemd,
};
use crate::system::{Host, Instance, InstanceType, PassdbAccount, SharedGroup, UsersBackend};
use serde_json::json;

fn instance(name: &str, status: &str) -> Instance {
    Instance {
        name: name.to_string(),
        instance_type: InstanceType::Container,
        status: Some(status.to_string()),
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

pub(super) fn host(accounts: FakeAccounts, incus: FakeIncus) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_accounts(Box::new(accounts))
    .with_incus(Box::new(incus))
    .with_machine(Box::new(FakeMachine::default()))
}

fn answer(name: &str, host: &Host) -> Result<String> {
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find(name).expect("the operation");
    operation
        .call(&requester, &json!({}), host)
        .map(|answer| answer.sys_lines().to_string())
}

pub(super) fn local(accounts: FakeAccounts) -> FakeAccounts {
    FakeAccounts {
        backend: Some(UsersBackend::Local),
        ..accounts
    }
}

pub(super) fn account(name: &str, is_enabled: bool) -> PassdbAccount {
    PassdbAccount {
        name: name.to_string(),
        is_enabled,
    }
}

pub(super) fn group(name: &str, members: &str) -> SharedGroup {
    SharedGroup {
        name: name.to_string(),
        members: members.to_string(),
    }
}

#[test]
fn the_local_users_have_name_state_and_the_groups_that_name_them() {
    let accounts = local(FakeAccounts {
        passdb: Some(vec![
            account("bob", false),
            account("adminuser", true),
            account("anna", true),
        ]),
        groups: vec![
            group("staff", "anna,bob"),
            group("empty", ""),
            group("kids", "bob"),
        ],
        full_names: [("anna".to_string(), "Anna A".to_string())].into(),
        ..FakeAccounts::default()
    });
    let found = answer("users list", &host(accounts, FakeIncus::default())).expect("lines");
    assert_eq!(
        found,
        "adminuser\t\tenabled\t\nanna\tAnna A\tenabled\tstaff\nbob\t\tdisabled\tkids,staff\n"
    );
}

#[test]
fn the_local_groups_are_sorted_without_regard_to_case() {
    let accounts = local(FakeAccounts {
        groups: vec![
            group("staff", "anna,bob"),
            group("Empty", ""),
            group("alpha", "x"),
        ],
        ..FakeAccounts::default()
    });
    let found = answer("users groups", &host(accounts, FakeIncus::default())).expect("lines");
    assert_eq!(found, "alpha\tx\nEmpty\t\nstaff\tanna,bob\n");
}

#[test]
fn a_password_database_that_fails_fails_the_list() {
    let accounts = local(FakeAccounts::default());
    assert!(answer("users list", &host(accounts, FakeIncus::default())).is_err());
}

pub(super) const PEOPLE: &str = "# record 1\ndn: CN=Anna A,CN=Users,DC=home,DC=lan\nsAMAccountName: anna\ndisplayName: Anna A\nuserAccountControl: 512\nprimaryGroupID: 513\n\n# record 2\ndn: CN=Bob,CN=Users,DC=home,DC=lan\nsAMAccountName: bob\nuserAccountControl: 514\nprimaryGroupID: 513\n\n# record 3\ndn: CN=krbtgt,CN=Users,DC=home,DC=lan\nsAMAccountName: krbtgt\nuserAccountControl: 514\nprimaryGroupID: 513\n\n# record 4\ndn: CN=Administrator,CN=Users,DC=home,DC=lan\nsAMAccountName: Administrator\nuserAccountControl: 512\nprimaryGroupID: 513\n\n# returned 4 records\n";
pub(super) const GROUPS: &str = "dn: CN=Family,CN=Users,DC=home,DC=lan\nsAMAccountName: Family\nmember: CN=Anna A,CN=Users,DC=home,DC=lan\nmember: CN=Bob,CN=Users,DC=home,DC=lan\n\ndn: CN=Domain Users,CN=Users,DC=home,DC=lan\nsAMAccountName: Domain Users\n\ndn: CN=Domain Admins,CN=Users,DC=home,DC=lan\nsAMAccountName: Domain Admins\nmember: CN=Administrator,CN=Users,DC=home,DC=lan\n\ndn: CN=Administrators,CN=Builtin,DC=home,DC=lan\nsAMAccountName: Administrators\n\ndn: CN=DnsAdmins,CN=Users,DC=home,DC=lan\nsAMAccountName: DnsAdmins\n\ndn: CN=Empty,CN=Users,DC=home,DC=lan\nsAMAccountName: Empty\n";

pub(super) fn controller(people: &str, groups: &str) -> FakeIncus {
    let mut incus = FakeIncus::with(vec![instance("dc1", "Running")]);
    let search = "dc1 ldbsearch -H /var/lib/samba/private/sam.ldb";
    incus.exec_answers.insert(
        format!("{search} (&(objectCategory=person)(objectClass=user)) sAMAccountName displayName userAccountControl primaryGroupID"),
        people.to_string(),
    );
    incus.exec_answers.insert(
        format!("{search} (objectClass=group) sAMAccountName member"),
        groups.to_string(),
    );
    incus
}

pub(super) fn domain(incus: FakeIncus) -> Host {
    host(
        FakeAccounts {
            backend: Some(UsersBackend::Domain),
            ..FakeAccounts::default()
        },
        incus,
    )
}

#[test]
fn the_users_of_the_domain_have_their_groups_and_the_domain_users_through_the_primary_group() {
    let found = answer("users list", &domain(controller(PEOPLE, GROUPS))).expect("lines");
    assert_eq!(
        found,
        "Administrator\t\tenabled\tDomain Users,Domain Admins\nanna\tAnna A\tenabled\tFamily,Domain Users\nbob\t\tdisabled\tFamily,Domain Users\n"
    );
}

#[test]
fn the_groups_of_the_domain_leave_out_what_the_domain_needs_itself() {
    let found = answer("users groups", &domain(controller(PEOPLE, GROUPS))).expect("lines");
    assert_eq!(
        found,
        "Domain Admins\tAdministrator\nDomain Users\tanna,bob,Administrator\nEmpty\t\nFamily\tanna,bob\n"
    );
}

#[test]
fn a_value_after_two_colons_is_base64_and_a_continued_line_is_joined() {
    let people = "dn: CN=Zoe,DC=h\nsAMAccountName: zoe\ndisplayName:: WsO2ZSBN\n w7xsbGVy\nuserAccountControl: 512\nprimaryGroupID: 1000\n";
    let found = answer("users list", &domain(controller(people, ""))).expect("lines");
    assert_eq!(found, "zoe\tZöe Müller\tenabled\t\n");
}

#[test]
fn a_record_without_a_name_hands_its_other_values_to_the_next() {
    // the awk program drops the record of "CN=Ghost" but keeps its displayName and userAccountControl for the next record
    let people = "dn: CN=Ghost,DC=h\ndisplayName: Ghost Name\nuserAccountControl: 514\n\ndn: CN=Real,DC=h\nsAMAccountName: real\n";
    let found = answer("users list", &domain(controller(people, ""))).expect("lines");
    assert_eq!(found, "real\tGhost Name\tdisabled\t\n");
}

#[test]
fn the_name_of_the_controller_is_found_as_the_shell_finds_it() {
    let mut incus = FakeIncus::with(vec![
        instance("dc10", "Running"),
        instance("dc2", "Running"),
    ]);
    let base = "dc2 ldbsearch -H /var/lib/samba/private/sam.ldb";
    incus.exec_answers.insert(
        format!("{base} (&(objectCategory=person)(objectClass=user)) sAMAccountName displayName userAccountControl primaryGroupID"),
        "dn: CN=A,DC=h\nsAMAccountName: a\n".to_string(),
    );
    incus.exec_answers.insert(
        format!("{base} (objectClass=group) sAMAccountName member"),
        String::new(),
    );
    assert_eq!(
        answer("users list", &domain(incus)).expect("lines"),
        "a\t\tenabled\t\n"
    );
}

#[test]
fn no_controller_and_a_stopped_one_are_refused_with_the_words_of_the_script() {
    let none = answer("users list", &domain(FakeIncus::default())).expect_err("none");
    assert_eq!(
        none.to_string(),
        "No domain controller: this server has no instance 'dc1' (guide: Benutzer und Freigaben)."
    );
    let stopped = answer(
        "users list",
        &domain(FakeIncus::with(vec![instance("dc1", "Stopped")])),
    )
    .expect_err("stopped");
    assert!(
        stopped
            .to_string()
            .contains("The domain controller 'dc1' is not running."),
        "{stopped}"
    );
}

#[test]
fn the_sort_folds_the_case_and_breaks_a_tie_by_the_bytes() {
    let lines = ["b", "B", "a", "A", "Ab", "aB"]
        .map(str::to_string)
        .to_vec();
    assert_eq!(
        super::sorted_folded(lines),
        ["A", "a", "Ab", "aB", "B", "b"]
    );
}

// ---- users details and users group-details

fn answer_with(name: &str, input: &serde_json::Value, host: &Host) -> Result<String> {
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    find(name)
        .expect("the operation")
        .call(&requester, input, host)
        .map(|answer| answer.sys_lines().to_string())
}

#[test]
fn the_details_of_a_local_user_are_the_full_name_and_two_empty_fields() {
    let accounts = local(FakeAccounts {
        passdb: Some(vec![account("anna", true), account("bob", true)]),
        full_names: [("anna".to_string(), "Anna A".to_string())].into(),
        ..FakeAccounts::default()
    });
    let host = host(accounts, FakeIncus::default());
    assert_eq!(
        answer_with("users details", &json!({"name": "anna"}), &host).expect("lines"),
        "full\tAnna A\nmail\t-\ndescription\t-\n"
    );
    assert_eq!(
        answer_with("users details", &json!({"name": "bob"}), &host).expect("lines"),
        "full\t-\nmail\t-\ndescription\t-\n"
    );
    let unknown = answer_with("users details", &json!({"name": "Anna"}), &host)
        .expect_err("case counts locally");
    assert_eq!(unknown.to_string(), "No user called 'Anna'.");
}

#[test]
fn the_details_of_a_local_group_are_one_empty_description() {
    let accounts = local(FakeAccounts {
        groups: vec![group("staff", "anna")],
        ..FakeAccounts::default()
    });
    let host = host(accounts, FakeIncus::default());
    assert_eq!(
        answer_with("users group-details", &json!({"name": "staff"}), &host).expect("lines"),
        "description\t-\n"
    );
    let unknown =
        answer_with("users group-details", &json!({"name": "nope"}), &host).expect_err("unknown");
    assert_eq!(unknown.to_string(), "No group called 'nope'.");
}

fn with_entry(filter: &str, entry: &str) -> FakeIncus {
    let mut incus = controller(PEOPLE, GROUPS);
    incus.exec_answers.insert(
        format!("dc1 ldbsearch -H /var/lib/samba/private/sam.ldb {filter}"),
        entry.to_string(),
    );
    incus
}

#[test]
fn the_details_of_a_domain_user_come_from_the_directory_with_base64_and_folded_lines() {
    let filter = "(&(objectCategory=person)(objectClass=user)(sAMAccountName=anna)) displayName mail description";
    let entry = "dn: CN=Anna A,CN=Users,DC=home,DC=lan\ndisplayName:: WsO2ZSBN\n w7xsbGVy\nmail: anna@home.lan\n";
    let host = domain(with_entry(filter, entry));
    // the name is looked for without regard to case, and the filter is made of the name of the directory
    assert_eq!(
        answer_with("users details", &json!({"name": "ANNA"}), &host).expect("lines"),
        "full\tZöe Müller\nmail\tanna@home.lan\ndescription\t-\n"
    );
}

#[test]
fn the_details_of_a_domain_group_and_a_name_the_directory_does_not_have() {
    let entry = "dn: CN=Family,DC=h\ndescription: Our family\n";
    let host = domain(with_entry(
        "(&(objectClass=group)(sAMAccountName=Family)) description",
        entry,
    ));
    assert_eq!(
        answer_with("users group-details", &json!({"name": "family"}), &host).expect("lines"),
        "description\tOur family\n"
    );
    let unknown = answer_with("users details", &json!({"name": "x)(objectClass=*"}), &host)
        .expect_err("unknown");
    assert_eq!(unknown.to_string(), "No user called 'x)(objectClass=*'.");
}

#[test]
fn a_value_with_a_line_end_makes_lines_the_way_the_awk_program_takes_them() {
    let filter = "(&(objectClass=group)(sAMAccountName=Family)) description";
    // description:: "one\ntwo\tthree"
    let entry = "dn: CN=Family,DC=h\ndescription:: b25lCnR3bwl0aHJlZQ==\n";
    let host = domain(with_entry(filter, entry));
    assert_eq!(
        answer_with("users group-details", &json!({"name": "Family"}), &host).expect("lines"),
        "description\tone\ntwo\tthree\n"
    );
}
