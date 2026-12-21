use super::*;
use crate::system::fake::{FakeGit, FakeHealthState};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn checkout() -> FakeGit {
    FakeGit {
        folder: "/etc/nixos".to_string(),
        checkout: true,
        upstream: Some("origin/main".to_string()),
        ahead: Some(0),
        behind: Some(0),
        head: Some(HEAD.to_string()),
        ..FakeGit::default()
    }
}

fn found(git: FakeGit, rebuild: Option<&str>) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_git(Box::new(git))
    .with_health_state(Box::new(FakeHealthState {
        last_rebuild: rebuild.map(str::to_string),
        ..FakeHealthState::default()
    }));
    drift(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

#[test]
fn a_clean_checkout_that_was_built_says_nothing() {
    assert!(found(checkout(), Some(&format!("rev={HEAD}\n"))).is_empty());
    assert!(found(checkout(), None).is_empty());
}

#[test]
fn no_checkout_says_nothing() {
    let git = FakeGit {
        checkout: false,
        dirty: true,
        ..checkout()
    };
    assert!(found(git, None).is_empty());
}

#[test]
fn uncommitted_changes_are_named_with_the_folder() {
    let git = FakeGit {
        dirty: true,
        ..checkout()
    };
    let problems = found(git, None);
    assert_eq!(problems[0].0, "config:dirty");
    assert_eq!(
        problems[0].1,
        "/etc/nixos has uncommitted changes, so Git does not match what runs and `hs update` may stop. Look at: git -C /etc/nixos status"
    );
}

#[test]
fn a_branch_that_diverged_or_is_ahead_is_told_apart() {
    let diverged = found(
        FakeGit {
            ahead: Some(2),
            behind: Some(3),
            ..checkout()
        },
        None,
    );
    assert_eq!(diverged[0].0, "config:diverged");
    assert!(
        diverged[0]
            .1
            .contains("2 local and 3 new upstream commit(s)")
    );
    assert!(diverged[0].1.ends_with("log --oneline @{u}.."));
    let ahead = found(
        FakeGit {
            ahead: Some(1),
            ..checkout()
        },
        None,
    );
    assert_eq!(ahead[0].0, "config:ahead");
    assert_eq!(
        ahead[0].1,
        "/etc/nixos has 1 commit(s) that are not pushed. Push them: git -C /etc/nixos push"
    );
    // behind alone is no drift, and no upstream or no count says nothing
    assert!(
        found(
            FakeGit {
                behind: Some(4),
                ..checkout()
            },
            None
        )
        .is_empty()
    );
    assert!(
        found(
            FakeGit {
                upstream: None,
                ahead: Some(5),
                ..checkout()
            },
            None
        )
        .is_empty()
    );
    assert!(
        found(
            FakeGit {
                ahead: None,
                behind: Some(1),
                ..checkout()
            },
            None
        )
        .is_empty()
    );
}

#[test]
fn a_system_built_from_another_revision_is_told_with_eight_characters() {
    let problems = found(checkout(), Some("x=1\nrev=fedcba9876543210\nrev=other\n"));
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].0, "config:unbuilt");
    assert_eq!(
        problems[0].1,
        "the running system was built from fedcba98, the checkout is at 01234567. Apply it: hs rebuild"
    );
    // an empty revision, or a file without one, says nothing
    assert!(found(checkout(), Some("rev=\n")).is_empty());
    assert!(found(checkout(), Some("revision=abc\n")).is_empty());
}
