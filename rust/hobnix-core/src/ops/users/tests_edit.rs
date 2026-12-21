//! `users user-edit` and `users group-edit` against the fake host.

use super::tests::{GROUPS, PEOPLE, account, controller, domain, group, host, local};
use super::tests_change::Steps;
use crate::ops::Change;
use crate::ops::users::change::EditInput;
use crate::ops::users::ldif::base64_encoded;
use crate::ops::users::{UsersGroupEdit, UsersUserEdit};
use crate::system::fake::{FakeAccounts, FakeIncus};

fn edit(name: &str, edits: &[&str]) -> EditInput {
    EditInput {
        name: name.to_string(),
        edits: edits.iter().map(ToString::to_string).collect(),
    }
}

const SEARCH: &str = "dc1 ldbsearch -H /var/lib/samba/private/sam.ldb";

fn with_names(incus: &mut FakeIncus) {
    incus.exec_answers.insert(
        format!("{SEARCH} (&(objectCategory=person)(objectClass=user)(sAMAccountName=anna)) dn"),
        "dn: CN=Anna A,CN=Users,DC=home,DC=lan\n".to_string(),
    );
    incus.exec_answers.insert(
        format!("{SEARCH} (&(objectClass=group)(sAMAccountName=Family)) dn"),
        "dn: CN=Family,CN=Users,DC=home,DC=lan\n".to_string(),
    );
}

fn local_host() -> crate::system::Host {
    host(
        local(FakeAccounts {
            scripts: "/s".to_string(),
            passdb: Some(vec![account("anna", true)]),
            groups: vec![group("staff", "")],
            ..FakeAccounts::default()
        }),
        FakeIncus::default(),
    )
}

#[test]
fn base64_is_written_as_base64_does() {
    for (text, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
    ] {
        assert_eq!(base64_encoded(text.as_bytes()), encoded);
    }
}

#[test]
fn the_plan_has_the_lines_of_the_script_in_the_order_asked() {
    let host = domain(controller(PEOPLE, GROUPS));
    let input = edit(
        "anna",
        &["description=-", "full=Anna Muster", "mail=a@home.lan"],
    );
    let plan = <UsersUserEdit as Change>::plan(&input, &host).expect("plan");
    assert_eq!(plan.facts.heading, "change the details of anna");
    assert_eq!(
        plan.steps,
        [
            "clear the description",
            "set the full name to Anna Muster",
            "set the email to a@home.lan"
        ]
    );
    assert_eq!(
        plan.notes.len(),
        1,
        "a full name brings the note about the login name"
    );
    assert_eq!(
        plan.facts.command,
        "bash /manage-users.sh --edit user anna --description - --full Anna Muster --mail a@home.lan"
    );
    let group =
        <UsersGroupEdit as Change>::plan(&edit("Family", &["description=x"]), &host).expect("plan");
    assert!(group.notes.is_empty());
}

#[test]
fn the_checks_refuse_with_the_words_of_the_script() {
    let host = domain(controller(PEOPLE, GROUPS));
    let refusal = |kind: bool, input: EditInput| {
        let result = if kind {
            <UsersUserEdit as Change>::plan(&input, &host)
        } else {
            <UsersGroupEdit as Change>::plan(&input, &host)
        };
        result.expect_err("refused").to_string()
    };
    assert_eq!(
        refusal(true, edit("nobody", &["full=X"])),
        "No user called 'nobody'."
    );
    assert_eq!(
        refusal(false, edit("Nope", &["description=x"])),
        "No group called 'Nope'."
    );
    assert_eq!(
        refusal(false, edit("Domain Users", &["description=x"])),
        "'Domain Users' is a group the domain needs."
    );
    assert_eq!(
        refusal(true, edit("anna", &["mail=anna"])),
        "Invalid email address."
    );
    assert_eq!(
        refusal(true, edit("anna", &["full=-x;"])),
        "Invalid full name: letters, digits, spaces, dot, dash and apostrophe only."
    );
    let long = format!("description={}", "a".repeat(256));
    assert_eq!(
        refusal(true, edit("anna", &[long.as_str()])),
        "Invalid description: one line, up to 255 characters."
    );
}

#[test]
fn a_server_without_a_domain_changes_only_the_full_name() {
    let host = local_host();
    assert!(<UsersUserEdit as Change>::plan(&edit("anna", &["full=Anna Muster"]), &host).is_ok());
    let mail = <UsersUserEdit as Change>::plan(&edit("anna", &["mail=a@b.lan"]), &host)
        .expect_err("refused");
    assert_eq!(mail.to_string(), "Only with a domain.");
    let group = <UsersGroupEdit as Change>::plan(&edit("staff", &["description=x"]), &host)
        .expect_err("refused");
    assert_eq!(group.to_string(), "Only with a domain.");
}

#[test]
fn the_job_changes_a_local_full_name_and_a_domain_through_ldbmodify() {
    let accounts = FakeAccounts {
        scripts: "/s".to_string(),
        passdb: Some(vec![account("anna", true)]),
        ..FakeAccounts::default()
    };
    let probe = accounts.changes.clone();
    let host = host(local(accounts), FakeIncus::default());
    <UsersUserEdit as Change>::apply(&edit("anna", &["full=-"]), &mut Steps::default(), &host)
        .expect("apply");
    assert_eq!(probe.calls(), ["full-name anna "]);

    let mut incus = controller(PEOPLE, GROUPS);
    with_names(&mut incus);
    let (changes, inputs) = (incus.changes.clone(), incus.inputs.clone());
    let input = edit(
        "anna",
        &["full=Anna Muster", "mail=-", "description=the mother"],
    );
    <UsersUserEdit as Change>::apply(&input, &mut Steps::default(), &domain(incus)).expect("apply");
    assert_eq!(
        changes.calls(),
        ["exec dc1 ldbmodify -H /var/lib/samba/private/sam.ldb"]
    );
    assert_eq!(
        inputs.calls(),
        [
            "dc1 dn:: Q049QW5uYSBBLENOPVVzZXJzLERDPWhvbWUsREM9bGFu\nchangetype: modify\nreplace: displayName\ndisplayName:: QW5uYSBNdXN0ZXI=\n-\nreplace: givenName\ngivenName:: QW5uYQ==\n-\nreplace: sn\nsn:: TXVzdGVy\n-\nreplace: mail\n-\nreplace: description\ndescription:: dGhlIG1vdGhlcg==\n-\n"
        ]
    );
}
