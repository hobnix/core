use super::*;
use crate::system::MitigationMarks;
use crate::system::fake::FakeHealthState;

fn found(marks: MitigationMarks) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_health_state(Box::new(FakeHealthState {
        marks,
        ..FakeHealthState::default()
    }));
    mitigation(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

#[test]
fn no_marker_no_problem() {
    assert!(found(MitigationMarks::default()).is_empty());
}

#[test]
fn a_freeze_names_the_pool_and_the_paused_apps() {
    let problems = found(MitigationMarks {
        frozen: Some("pools=tank\nskipped=a\n".to_string()),
        paused_apps: Some("web\nnextcloud, x\n".to_string()),
        ..MitigationMarks::default()
    });
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].0, "mitigation:frozen");
    assert_eq!(
        problems[0].1,
        "pool tank is almost full, so the apps that write to it are frozen: web, nextcloud,  x. Samba still works. Free space, then let them run: hs storage incident resume"
    );
    // a mark without paused apps is a freeze that was resumed
    assert!(
        found(MitigationMarks {
            frozen: Some("pools=tank\n".to_string()),
            ..MitigationMarks::default()
        })
        .is_empty()
    );
}

#[test]
fn what_a_lock_kept_out_is_told_unless_it_is_paused_by_now() {
    let marks = MitigationMarks {
        blocked: Some(
            "pools=tank\nweb\tbackup\nmail\tscrub\ndone\tmove\nlast\tno newline".to_string(),
        ),
        paused_apps: Some("done\n".to_string()),
        ..MitigationMarks::default()
    };
    let problems = found(marks.clone());
    assert_eq!(
        problems[0].1,
        "pool tank is almost full, but some apps that write to it are not frozen, because another command holds them: web (backup), mail (scrub). The next health check tries again."
    );
    // everything is paused by now: nothing to tell
    let all = MitigationMarks {
        paused_apps: Some("web\nmail\ndone\n".to_string()),
        ..marks.clone()
    };
    assert!(found(all).is_empty());
    // the freeze was resumed: the mark of the freeze stays, nothing is paused
    let resumed = MitigationMarks {
        frozen: Some("pools=tank\n".to_string()),
        paused_apps: None,
        ..marks
    };
    assert!(
        found(resumed)
            .iter()
            .all(|(key, _)| key != "mitigation:blocked")
    );
}

#[test]
fn apps_that_could_not_be_listed_are_sorted_as_lines_then_trimmed_and_left_out_when_paused() {
    let problems = found(MitigationMarks {
        unlisted: Some("zeta\nalpha\n  beta \nalpha\nlisted\n".to_string()),
        paused_apps: Some("listed\n".to_string()),
        ..MitigationMarks::default()
    });
    assert_eq!(
        problems[0].1,
        "apps are paused for a storage incident but are not on the list of paused apps, which could not be written, so hs storage incident resume does not know them: beta, alpha, zeta. Free space, then let each run by hand: incus resume beta; incus resume alpha; incus resume zeta"
    );
    assert!(
        found(MitigationMarks {
            unlisted: Some("listed\n".to_string()),
            paused_apps: Some("listed\n".to_string()),
            ..MitigationMarks::default()
        })
        .is_empty()
    );
}

#[test]
fn a_started_backup_and_a_pause_are_told() {
    let problems = found(MitigationMarks {
        backup: Some("disk:sda:smart\nmore\n".to_string()),
        bulk_pause: Some("auto=1\nkeys=disk:sda:smart,zfs:tank:DEGRADED\nsince=5\n".to_string()),
        ..MitigationMarks::default()
    });
    assert_eq!(problems.len(), 2);
    assert!(
        problems[0]
            .1
            .starts_with("disk:sda:smart: a disk is failing")
    );
    assert_eq!(
        problems[1].1,
        "the parity sync, the scrub and the cache mover are paused because of disk:sda:smart, zfs:tank:DEGRADED. Nothing was deleted or changed. Fix the cause, or lift the pause: hs health resume"
    );
    // a pause file that says nothing about keys is still a pause
    assert_eq!(
        found(MitigationMarks {
            bulk_pause: Some(String::new()),
            ..MitigationMarks::default()
        })
        .len(),
        1
    );
}
