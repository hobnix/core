use super::*;
use crate::system::fake::FakeHealthState;

const NOW: i64 = 1_800_000_000;

fn run(
    check: fn(&Host, i64) -> Result<Vec<Problem>>,
    state: FakeHealthState,
) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_health_state(Box::new(state));
    check(&host, NOW)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

fn keys(found: &[(String, String)]) -> Vec<&str> {
    found.iter().map(|(key, _)| key.as_str()).collect()
}

fn backup_of(text: &str) -> Vec<(String, String)> {
    run(
        backup,
        FakeHealthState {
            backup_state: Some(text.to_string()),
            ..FakeHealthState::default()
        },
    )
}

#[test]
fn no_state_file_means_no_problem() {
    assert!(run(backup, FakeHealthState::default()).is_empty());
    assert!(run(selftest, FakeHealthState::default()).is_empty());
    assert!(run(storage_locked, FakeHealthState::default()).is_empty());
}

#[test]
fn a_locked_storage_is_one_problem_with_the_next_step() {
    let found = run(
        storage_locked,
        FakeHealthState {
            is_locked: true,
            ..FakeHealthState::default()
        },
    );
    assert_eq!(keys(&found), ["storage:locked"]);
    assert!(found[0].1.ends_with("Run: hs unlock"));
}

#[test]
fn the_backup_is_stale_after_36_hours_and_failed_when_the_status_says_so() {
    let at = |hours: i64| format!("last_ok={}\nstatus=ok\nused_pct=40\n", NOW - hours * 3600);
    assert!(backup_of(&at(36)).is_empty());
    let stale = backup_of(&at(37));
    assert_eq!(keys(&stale), ["backup:stale"]);
    assert!(
        stale[0]
            .1
            .starts_with("last successful backup is 37 hours old.")
    );
    let failed = backup_of(&format!("last_ok={NOW}\nstatus=failed\n"));
    assert_eq!(keys(&failed), ["backup:failed"]);
    assert_eq!(keys(&backup_of("status=new\n")), Vec::<&str>::new());
    assert_eq!(keys(&backup_of("status=ok\n")), ["backup:never"]);
}

#[test]
fn the_drills_the_offsite_copy_and_the_full_disk_each_have_their_key() {
    let old = NOW - 46 * DAY;
    let text = format!(
        "last_ok={NOW}\nstatus=ok\ndrill_ok={old}\ndrill_ct_ok={}\noffsite=1\nused_pct=85\n",
        NOW - 91 * DAY
    );
    assert_eq!(
        keys(&backup_of(&text)),
        [
            "backup:drill",
            "backup:drill-ct",
            "backup:offsite",
            "backup:full"
        ]
    );
    let never = format!("last_ok={NOW}\nfirst_ok={old}\nused_pct=84\n");
    let found = backup_of(&never);
    assert_eq!(keys(&found), ["backup:drill"]);
    assert_eq!(
        found[0].1,
        "no restore drill has succeeded yet. Try: hs backup drill"
    );
}

#[test]
fn a_self_test_that_is_overdue_is_reported_with_its_days() {
    let text = format!("short={}\nlong={}\n", NOW - 15 * DAY, NOW - 46 * DAY);
    let found = run(
        selftest,
        FakeHealthState {
            selftest_state: Some(text),
            ..FakeHealthState::default()
        },
    );
    assert_eq!(keys(&found), ["selftest:short", "selftest:long"]);
    assert_eq!(
        found[1].1,
        "no long disk self-test for 46 days. Details: journalctl -u hs-selftest-long"
    );
}

#[test]
fn a_detached_disk_and_a_recovery_are_reported_only_after_their_time() {
    let file = |name: &str, text: &str, changed: Option<i64>| MarkerFile {
        name: name.to_string(),
        text: text.to_string(),
        changed,
    };
    let detached_found = run(
        detached,
        FakeHealthState {
            detached: vec![
                file("sdb", &(NOW - 7_201).to_string(), None),
                file("sdc", &(NOW - 7_200).to_string(), None),
                file("sdd", "not a time", None),
            ],
            ..FakeHealthState::default()
        },
    );
    assert_eq!(keys(&detached_found), ["detached:sdb"]);
    assert!(
        detached_found[0]
            .1
            .starts_with("sdb has been detached for 2 hours:")
    );
    let recovering_found = run(
        recovering,
        FakeHealthState {
            recovering: vec![
                file("sde", "", Some(NOW - 3 * DAY - 1)),
                file("sdf", "", Some(NOW - 3 * DAY)),
                file("sdg", "", None),
            ],
            ..FakeHealthState::default()
        },
    );
    assert_eq!(keys(&recovering_found), ["recovering:sde"]);
    assert!(recovering_found[0].1.contains("out of the pool for 3 days"));
}
