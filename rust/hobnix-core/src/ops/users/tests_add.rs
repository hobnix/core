//! `users user-add` against the fake host: the checks, the codes of the refusals, the order of the job and where the password goes.

use super::tests::{GROUPS, PEOPLE, account, controller, domain, group, host, local};
use crate::Secret;
use crate::ops::users::UserRefusal;
use crate::ops::users::UsersUserAdd;
use crate::ops::users::change::UserAddInput;
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::system::Host;
use crate::system::fake::{FakeAccounts, FakeIncus};
use crate::{Error, Result};

const PASSWORD: &str = "Hunter3-secret";

#[derive(Default)]
struct Job {
    lines: Vec<String>,
}

impl JobContext for Job {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.lines.push(text.to_string());
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, _name: CredentialName) -> Result<Secret> {
        Ok(Secret::new(PASSWORD))
    }
}

fn input(name: &str, full: Option<&str>, groups: &[&str]) -> UserAddInput {
    UserAddInput {
        name: name.to_string(),
        full: full.map(str::to_string),
        groups: groups.iter().map(ToString::to_string).collect(),
    }
}

fn accounts() -> FakeAccounts {
    local(FakeAccounts {
        scripts: "/s".to_string(),
        passdb: Some(vec![account("anna", true)]),
        groups: vec![group("staff", ""), group("kids", "")],
        unix_accounts: vec!["anna".to_string()],
        ..FakeAccounts::default()
    })
}

fn local_host() -> Host {
    host(accounts(), FakeIncus::default())
}

fn code_of(error: &Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<UserRefusal>())
        .map(|refusal| refusal.code())
}

fn refusal(result: Result<crate::ops::Plan<super::change::PlanFacts>>) -> Error {
    result.expect_err("refused")
}

#[test]
fn the_plan_has_the_steps_the_note_and_then_the_groups_as_the_script_prints_them() {
    let plan = <UsersUserAdd as Change>::plan(
        &input("newbie", Some("New Bee"), &["staff", "kids"]),
        &local_host(),
    )
    .expect("plan");
    assert_eq!(plan.facts.heading, "create the user newbie");
    assert_eq!(
        plan.steps,
        ["create the account (New Bee)", "set its password"]
    );
    assert!(plan.notes[0].starts_with("The user can open shares and nothing else"));
    assert_eq!(
        plan.facts.late_steps,
        ["add newbie to staff", "add newbie to kids"]
    );
    assert_eq!(
        plan.facts.command,
        "bash /s/user-change.sh apply-secret user-add newbie"
    );
    let bare = <UsersUserAdd as Change>::plan(
        &input("newbie", None, &[]),
        &domain(controller(PEOPLE, GROUPS)),
    )
    .expect("plan");
    assert_eq!(bare.steps[0], "create the account");
    assert!(bare.notes[0].starts_with("The user is in the group Domain Users and has no access"));
}

#[test]
fn the_checks_refuse_with_the_words_of_the_script() {
    let local = local_host();
    let text = |name: &str, full: Option<&str>| {
        refusal(<UsersUserAdd as Change>::plan(
            &input(name, full, &[]),
            &local,
        ))
        .to_string()
    };
    assert_eq!(text("anna", None), "A user called 'anna' exists already.");
    assert!(
        text("Anna", None)
            .starts_with("Invalid login name 'Anna': lowercase letters, digits, _ and -")
    );
    assert!(text(&"a".repeat(32), None).starts_with("Invalid login name"));
    assert!(<UsersUserAdd as Change>::plan(&input(&"a".repeat(31), None, &[]), &local).is_ok());
    assert_eq!(
        text("newbie", Some("-New")),
        "Invalid full name: letters, digits, spaces, dot, dash and apostrophe only."
    );
    let domain_host = domain(controller(PEOPLE, GROUPS));
    let in_domain = refusal(<UsersUserAdd as Change>::plan(
        &input(&"a".repeat(21), None, &[]),
        &domain_host,
    ));
    assert!(
        in_domain
            .to_string()
            .contains("(at most 20, starting with a letter)")
    );
    let exists = refusal(<UsersUserAdd as Change>::plan(
        &input("administrator", None, &[]),
        &domain_host,
    ));
    assert_eq!(
        exists.to_string(),
        "A user called 'administrator' exists already."
    );
}

#[test]
fn a_group_that_cannot_be_chosen_has_a_code_of_its_own() {
    let domain_host = domain(controller(PEOPLE, GROUPS));
    let forbidden = refusal(<UsersUserAdd as Change>::plan(
        &input("newbie", None, &["DOMAIN users"]),
        &domain_host,
    ));
    assert_eq!(
        forbidden.to_string(),
        "Every user is in Domain Users; that can't be chosen here."
    );
    assert_eq!(code_of(&forbidden), Some("user.group-forbidden"));
    let unknown = refusal(<UsersUserAdd as Change>::plan(
        &input("newbie", None, &["Family", "Nope"]),
        &domain_host,
    ));
    assert_eq!(unknown.to_string(), "No group called 'Nope'.");
    assert_eq!(code_of(&unknown), Some("user.group-unknown"));
}

#[test]
fn the_job_makes_a_local_account_sets_its_password_and_adds_the_groups() {
    let fake = accounts();
    let (changes, inputs) = (fake.changes.clone(), fake.inputs.clone());
    let mut job = Job::default();
    <UsersUserAdd as Change>::apply(
        &input("newbie", Some("New Bee"), &["staff", "kids"]),
        &mut job,
        &host(fake, FakeIncus::default()),
    )
    .expect("apply");
    assert_eq!(
        changes.calls(),
        [
            "useradd newbie New Bee",
            "password newbie",
            "add newbie staff",
            "add newbie kids"
        ]
    );
    assert_eq!(inputs.calls(), [format!("newbie {PASSWORD}")]);
    assert!(job.lines.iter().all(|line| !line.contains(PASSWORD)));
}

#[test]
fn an_account_whose_password_cannot_be_set_is_taken_out_again_without_a_trace_of_the_password() {
    let fake = FakeAccounts {
        is_password_failing: true,
        ..accounts()
    };
    let changes = fake.changes.clone();
    let error = <UsersUserAdd as Change>::apply(
        &input("newbie", None, &["staff"]),
        &mut Job::default(),
        &host(fake, FakeIncus::default()),
    )
    .expect_err("fails");
    assert_eq!(
        changes.calls(),
        ["useradd newbie ", "password newbie", "userdel newbie"]
    );
    assert_eq!(
        error.to_string(),
        "The Samba password of 'newbie' was not set; the account was not created."
    );
    let shown = format!("{error} {error:?} {:?}", error.message());
    assert!(!shown.contains(PASSWORD), "{shown}");
}

#[test]
fn the_job_creates_a_domain_user_with_the_password_on_the_input_and_flushes_after_the_groups() {
    let mut incus = controller(PEOPLE, GROUPS);
    let (changes, inputs) = (incus.changes.clone(), incus.inputs.clone());
    let fake = accounts();
    let flushes = fake.changes.clone();
    incus.change_failure = None;
    let host = host(
        FakeAccounts {
            backend: Some(crate::system::UsersBackend::Domain),
            ..fake
        },
        incus,
    );
    <UsersUserAdd as Change>::apply(
        &input("newbie", Some("New Bee Third"), &["Family"]),
        &mut Job::default(),
        &host,
    )
    .expect("apply");
    assert_eq!(
        changes.calls(),
        [
            "exec dc1 samba-tool user create newbie --given-name=New Bee --surname=Third",
            "exec dc1 samba-tool group addmembers Family newbie"
        ]
    );
    assert_eq!(inputs.calls(), [format!("dc1 {PASSWORD}\n{PASSWORD}\n")]);
    assert_eq!(flushes.calls(), ["flush"]);
}
