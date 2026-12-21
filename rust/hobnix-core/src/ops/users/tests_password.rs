//! `users password` against the fake host: where the password goes, and that it goes nowhere else.

use super::tests::{GROUPS, PEOPLE, account, controller, domain, host, local};
use crate::Secret;
use crate::ops::users::UsersPassword;
use crate::ops::users::change::NameInput;
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::system::fake::{FakeAccounts, FakeIncus};
use crate::{Error, Result};

const PASSWORD: &str = "Hunter2-secret";

fn shown(error: &Error) -> String {
    format!("{error} {error:?} {:?}", error.message())
}

/// A job that has a password and writes down what it is told.
#[derive(Default)]
struct Job {
    lines: Vec<String>,
    asked: Vec<String>,
}

impl JobContext for Job {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.lines.push(text.to_string());
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        self.asked.push(name.as_str().to_string());
        Ok(Secret::new(PASSWORD))
    }
}

fn input(name: &str) -> NameInput {
    NameInput {
        name: name.to_string(),
    }
}

fn local_accounts() -> FakeAccounts {
    local(FakeAccounts {
        scripts: "/s".to_string(),
        passdb: Some(vec![account("anna", true)]),
        ..FakeAccounts::default()
    })
}

#[test]
fn the_plan_has_the_lines_of_the_script_for_each_back_end() {
    let local_plan = <UsersPassword as Change>::plan(
        &input("anna"),
        &host(local_accounts(), FakeIncus::default()),
    )
    .expect("plan");
    assert_eq!(local_plan.facts.heading, "new password for anna");
    assert_eq!(
        local_plan.steps,
        ["set the new password for the Samba login"]
    );
    assert!(
        local_plan
            .notes
            .iter()
            .all(|note| note.contains("smbpasswd"))
    );
    assert!(
        local_plan
            .notes
            .iter()
            .any(|note| note.contains("It must not be empty; the job says"))
    );
    assert_eq!(
        local_plan.facts.command,
        "bash /s/user-change.sh apply-secret password anna"
    );
    let domain_plan =
        <UsersPassword as Change>::plan(&input("ANNA"), &domain(controller(PEOPLE, GROUPS)))
            .expect("plan");
    assert_eq!(
        domain_plan.steps,
        ["set the new password on the domain controller"]
    );
    assert!(
        domain_plan
            .notes
            .iter()
            .any(|note| note.contains("samba-tool"))
    );
}

#[test]
fn an_unknown_user_is_refused_and_the_admin_may_get_its_first_login() {
    let accounts = FakeAccounts {
        unix_accounts: vec!["adminuser".to_string()],
        ..local_accounts()
    };
    let host = host(accounts, FakeIncus::default());
    let unknown = <UsersPassword as Change>::plan(&input("nobody"), &host).expect_err("refused");
    assert_eq!(unknown.to_string(), "No user called 'nobody'.");
    // the admin has no Samba login yet, but is a Unix account: the first password is set here
    assert!(<UsersPassword as Change>::plan(&input("adminuser"), &host).is_ok());
}

#[test]
fn the_job_gives_a_local_password_to_the_input_of_smbpasswd_and_to_nothing_else() {
    let accounts = local_accounts();
    let (changes, inputs) = (accounts.changes.clone(), accounts.inputs.clone());
    let mut job = Job::default();
    <UsersPassword as Change>::apply(
        &input("anna"),
        &mut job,
        &host(accounts, FakeIncus::default()),
    )
    .expect("apply");
    assert_eq!(job.asked, ["user-password"]);
    assert_eq!(changes.calls(), ["password anna"]);
    assert_eq!(inputs.calls(), [format!("anna {PASSWORD}")]);
    assert!(job.lines.iter().all(|line| !line.contains(PASSWORD)));
}

#[test]
fn the_job_gives_a_domain_password_to_the_input_of_samba_tool_twice_and_to_nothing_else() {
    let incus = controller(PEOPLE, GROUPS);
    let (changes, inputs) = (incus.changes.clone(), incus.inputs.clone());
    let mut job = Job::default();
    <UsersPassword as Change>::apply(&input("anna"), &mut job, &domain(incus)).expect("apply");
    assert_eq!(
        changes.calls(),
        ["exec dc1 samba-tool user setpassword anna"]
    );
    // samba-tool asks twice
    assert_eq!(inputs.calls(), [format!("dc1 {PASSWORD}\n{PASSWORD}\n")]);
    assert!(job.lines.iter().all(|line| !line.contains(PASSWORD)));
}

#[test]
fn a_failed_local_tool_leaves_no_text_of_the_password() {
    let accounts = FakeAccounts {
        is_change_failing: true,
        ..local_accounts()
    };
    let host = host(accounts, FakeIncus::default());
    let error = <UsersPassword as Change>::apply(&input("anna"), &mut Job::default(), &host)
        .expect_err("fails");
    assert!(!shown(&error).contains(PASSWORD), "{}", shown(&error));
}

#[test]
fn a_failed_domain_tool_leaves_no_text_of_the_password() {
    let mut incus = controller(PEOPLE, GROUPS);
    incus.change_failure = Some(crate::system::SystemErrorKind::Exited(Some(1)));
    let error =
        <UsersPassword as Change>::apply(&input("anna"), &mut Job::default(), &domain(incus))
            .expect_err("fails");
    assert!(!shown(&error).contains(PASSWORD), "{}", shown(&error));
}

#[test]
fn the_types_a_job_holds_show_no_password_in_their_debug_output() {
    let host = host(local_accounts(), FakeIncus::default());
    let plan = <UsersPassword as Change>::plan(&input("anna"), &host).expect("plan");
    let secret = Secret::new(PASSWORD);
    let debug = format!("{:?} {plan:?} {secret:?}", input("anna"));
    assert!(!debug.contains(PASSWORD), "{debug}");
}
