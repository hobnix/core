use super::*;
use crate::system::fake::{FakeHealthState, FakeStateDb};
use crate::system::{DiskRow, DiskState, RatedRow};
use std::collections::BTreeSet;

fn disk(serial: &str, state: &str, worse: bool, note: Option<&str>) -> DiskRow {
    DiskRow {
        serial: serial.to_string(),
        model: Some("WD Red".to_string()),
        dev: Some("sdb".to_string()),
        last_seen: Some(1_700_000_000),
        state: Some(state.to_string()),
        worse,
        note: note.map(str::to_string),
    }
}

fn lines(state: Option<DiskState>, now: u64) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_state_db(Box::new(FakeStateDb {
        state,
        days: [(1_700_000_000, "2023-11-14".to_string())].into(),
    }))
    .with_health_state(Box::new(FakeHealthState {
        now,
        ..FakeHealthState::default()
    }));
    StateProblems::read(&NoInput, &host)
        .expect("read")
        .sys_lines()
}

#[test]
fn no_database_says_nothing() {
    assert_eq!(lines(None, 0), "");
}

#[test]
fn a_missing_disk_and_a_worse_one_are_told_in_the_order_of_the_table() {
    let state = DiskState {
        disks: vec![
            disk("S1", "missing", false, None),
            disk("S2", "ok", true, Some("5 reallocated")),
            disk("S3", "ok", true, Some("covered by the baseline")),
            DiskRow {
                model: None,
                dev: None,
                note: None,
                ..disk("dev:sdc", "ok", true, None)
            },
        ],
        based: BTreeSet::from(["S3".to_string()]),
        ..DiskState::default()
    };
    assert_eq!(
        lines(Some(state), 0),
        "disk:S1:missing\tdisk WD Red (S/N S1) is missing since 2023-11-14 (it was sdb). Gone for good? Run: hs disk S1 forget\n\
         disk:S2:worse\tdisk WD Red (S/N S2) is getting worse: 5 reallocated. Details: hs disk sdb health\n\
         disk:dev:sdc:worse\tdisk disk is getting worse: None. Details: hs disk None health\n"
    );
}

#[test]
fn rated_disks_that_are_not_missing_are_told_by_their_level() {
    let rated = |serial: &str, level: &str, state: Option<&str>| RatedRow {
        serial: serial.to_string(),
        dev: Some("sda".to_string()),
        level: level.to_string(),
        note: Some("crc +3".to_string()),
        model: Some("T7".to_string()),
        state: state.map(str::to_string),
    };
    let state = DiskState {
        rated: vec![
            rated("A", "failing", Some("ok")),
            rated("B", "watch", None),
            rated("C", "failing", Some("missing")),
        ],
        ..DiskState::default()
    };
    assert_eq!(
        lines(Some(state), 0),
        "disk:A:smart-failing\tdisk T7 (S/N A) got worse since the last daily SMART check: crc +3. Replace it soon. Details: hs disk sda health\n\
         disk:B:smart-watch\tdisk T7 (S/N B) changed since the last daily SMART check: crc +3. Details: hs disk baseline\n"
    );
}

#[test]
fn a_stopped_collector_and_a_daily_check_that_did_not_run_are_told_with_whole_units() {
    let mut state = DiskState::default();
    state
        .meta
        .insert("collect_time".to_string(), "1000".to_string());
    state
        .meta
        .insert("baseline_time".to_string(), " 1000 ".to_string());
    assert_eq!(lines(Some(state.clone()), 1000 + 1800), "");
    assert_eq!(
        lines(Some(state.clone()), 1000 + 1801 + 120),
        "state:stale\tthe disk inventory was not updated for 32 minutes. Check: systemctl status hs-state-collect hs-deck-status\n"
    );
    assert_eq!(
        lines(Some(state), 1000 + 3 * 86_400 + 5),
        "state:stale\tthe disk inventory was not updated for 4320 minutes. Check: systemctl status hs-state-collect hs-deck-status\n\
         smart:stale\tthe daily SMART check has not run for 3 days. Check: systemctl status hs-smart-baseline\n"
    );
    // a time that is no number is no time
    let mut bad = DiskState::default();
    bad.meta
        .insert("collect_time".to_string(), "x1".to_string());
    assert_eq!(lines(Some(bad), 99_999_999), "");
}
