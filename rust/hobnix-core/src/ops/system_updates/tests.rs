use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::FakeGit;

fn lines(git: FakeGit) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_git(Box::new(git));
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("system updates").expect("the operation");
    let answer = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines");
    answer.sys_lines().to_string()
}

const NOTHING: &str = "behind\t0\nahead\t0\nupstream\t-\nfetched\t-\n";

#[test]
fn a_checkout_behind_its_upstream_has_four_rows() {
    let git = FakeGit {
        checkout: true,
        upstream: Some("origin/main".to_string()),
        behind: Some(2),
        ahead: Some(1),
        fetched: Some(1_700_000_000),
        ..FakeGit::default()
    };
    assert_eq!(
        lines(git),
        "behind\t2\nahead\t1\nupstream\torigin/main\nfetched\t1700000000\n"
    );
}

#[test]
fn nothing_to_report_is_zero_zero_and_dashes() {
    assert_eq!(lines(FakeGit::default()), NOTHING);
    let no_upstream = FakeGit {
        checkout: true,
        ..FakeGit::default()
    };
    assert_eq!(lines(no_upstream), NOTHING);
    // a name Git must not be asked about is no upstream
    let odd = FakeGit {
        checkout: true,
        upstream: Some("--output=x".to_string()),
        behind: Some(5),
        ..FakeGit::default()
    };
    assert_eq!(lines(odd), NOTHING);
}

#[test]
fn a_count_git_cannot_make_is_zero_and_a_missing_fetch_is_a_dash() {
    let git = FakeGit {
        checkout: true,
        upstream: Some("origin/main".to_string()),
        ..FakeGit::default()
    };
    assert_eq!(
        lines(git),
        "behind\t0\nahead\t0\nupstream\torigin/main\nfetched\t-\n"
    );
}
