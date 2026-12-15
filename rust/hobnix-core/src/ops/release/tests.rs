use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::{FakeGit, FakeParts};
use std::collections::{BTreeMap, BTreeSet};

fn lines(git: FakeGit, channel: Option<&str>) -> String {
    let parts = FakeParts {
        settings: channel
            .map(|name| BTreeMap::from([("updateChannel".to_string(), name.to_string())]))
            .unwrap_or_default(),
        ..FakeParts::default()
    };
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_git(Box::new(git))
    .with_parts(Box::new(parts));
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("release show").expect("the operation");
    let answer = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines");
    answer.sys_lines().to_string()
}

fn tags(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn the_newest_tag_is_by_version_a_release_above_its_betas_and_betas_only_when_asked() {
    let all = tags(&[
        "v1.4.0-beta.2",
        "v1.4.0",
        "v1.3.9",
        "v1.10.0-beta.1",
        "v1.4.0-beta.10",
        "v0.9.0",
        "v2",
        "v1.2.x",
        "vx",
    ]);
    assert_eq!(newest_tag(&all, false).as_deref(), Some("v1.4.0"));
    assert_eq!(newest_tag(&all, true).as_deref(), Some("v1.10.0-beta.1"));
    let betas = tags(&["v1.4.0-beta.2", "v1.4.0-beta.10", "v1.4.0-beta.9"]);
    assert_eq!(newest_tag(&betas, true).as_deref(), Some("v1.4.0-beta.10"));
    assert_eq!(newest_tag(&betas, false), None);
    assert_eq!(newest_tag(&[], true), None);
    // the numbers are compared by value, not as texts
    assert_eq!(
        newest_tag(&tags(&["v1.9.0", "v1.10.0", "v1.2.100"]), false).as_deref(),
        Some("v1.10.0")
    );
    // a carriage return at the end of a name is taken off (`tr -d '\r'`)
    assert_eq!(
        newest_tag(&tags(&["v1.0.0\r"]), false).as_deref(),
        Some("v1.0.0")
    );
    // the same version written with zeros in front: the line `sort` falls back to decides
    assert_eq!(
        newest_tag(&tags(&["v01.2.3", "v1.2.3"]), false).as_deref(),
        Some("v1.2.3")
    );
    assert_eq!(
        newest_tag(
            &tags(&[
                "v1.2.3-beta.1-beta.2",
                "v1.2.3.4",
                "v1.2.3-beta.",
                "v1.2.-beta.1"
            ]),
            true
        ),
        None
    );
}

fn checkout(head: &str) -> FakeGit {
    FakeGit {
        checkout: true,
        describe: Some("v1.0.0-3-gabc".to_string()),
        tags: tags(&["v1.0.0", "v1.1.0-beta.1"]),
        commits: BTreeMap::from([
            ("v1.0.0".to_string(), "aaa".to_string()),
            ("v1.1.0-beta.1".to_string(), "bbb".to_string()),
            ("origin/develop".to_string(), "ccc".to_string()),
        ]),
        head: Some(head.to_string()),
        ancestors: BTreeSet::from([
            ("aaa".to_string(), "bbb".to_string()),
            ("aaa".to_string(), "ccc".to_string()),
        ]),
        signed: BTreeSet::from(["v1.0.0".to_string()]),
        ..FakeGit::default()
    }
}

#[test]
fn the_channel_the_installed_version_the_three_offers_and_the_chosen_one() {
    assert_eq!(
        lines(checkout("bbb"), Some("beta")),
        "channel\tbeta\ninstalled\tv1.0.0-3-gabc\n\
         offer\tstable\tv1.0.0\tkept\noffer\tbeta\tv1.1.0-beta.1\tcurrent\noffer\tedge\torigin/develop\tupdate\n\
         ref\tv1.1.0-beta.1\nstate\tcurrent\nsigned\tno\n"
    );
}

#[test]
fn the_default_channel_is_stable_a_branch_is_never_signed_and_no_tag_is_none() {
    let found = lines(checkout("zzz"), Some("nightly"));
    assert!(found.starts_with("channel\tstable\n"));
    assert!(found.ends_with("ref\tv1.0.0\nstate\tupdate\nsigned\tyes\n"));
    let edge = lines(checkout("ccc"), Some("edge"));
    assert!(
        edge.ends_with("ref\torigin/develop\nstate\tcurrent\nsigned\t-\n"),
        "{edge}"
    );
    let untagged = FakeGit {
        checkout: true,
        ..FakeGit::default()
    };
    assert_eq!(
        lines(untagged, None),
        "channel\tstable\ninstalled\t-\n\
         offer\tstable\t-\tnone\noffer\tbeta\t-\tnone\noffer\tedge\torigin/develop\tunknown\n\
         ref\t-\nstate\tnone\nsigned\t-\n"
    );
}

#[test]
fn git_that_cannot_list_tags_ends_the_read_with_exit_code_one() {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_git(Box::new(FakeGit {
        cannot_list_tags: true,
        ..FakeGit::default()
    }));
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("release show").expect("the operation");
    let error = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect_err("no tags");
    assert_eq!(error.exit_code(), 1);
}
