//! The cases of `Facts._read` (scripts/web-serve.py; tests/web-live-test.py `test_login_facts_*`).

use super::*;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};

fn texts(facts: &[Fact]) -> Vec<(&str, &str)> {
    facts
        .iter()
        .map(|fact| (fact.dot.as_str(), fact.text.as_str()))
        .collect()
}

fn host(status: Option<(i32, &'static str)>) -> (Host, Changes) {
    let scripts = FakeScripts {
        overview_status: status,
        ..FakeScripts::default()
    };
    let changes = scripts.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    (host, changes)
}

#[test]
fn instances_backup_and_disks_make_three_lines() {
    let out = "backup\tok\t7200\nencryption\topen\ninstances\t3\t4\nsmart\t2\tsda WATCH\nversion\tv0.1.0\n";
    assert_eq!(
        texts(&facts_of(0, out, false)),
        [
            ("ok", "Encryption open · 3 of 4 instances running"),
            ("ok", "Last backup 2 hours ago"),
            ("warn", "Disks to look at: sda WATCH"),
        ]
    );
}

#[test]
fn a_locked_storage_says_so_instead_of_the_instances() {
    let out = "instances\t3\t4\nbackup\tfailed\t-\n";
    assert_eq!(
        texts(&facts_of(0, out, true)),
        [
            (
                "warn",
                "Storage is locked, nothing runs until it is unlocked"
            ),
            ("warn", "The last backup failed"),
        ]
    );
}

#[test]
fn the_backup_age_is_told_in_hours_or_days() {
    let line = |seconds: &str| facts_of(0, &format!("backup\tok\t{seconds}\n"), false);
    assert_eq!(
        texts(&line("100")),
        [("ok", "Last backup less than an hour ago")]
    );
    assert_eq!(texts(&line("172799")), [("ok", "Last backup 47 hours ago")]);
    assert_eq!(texts(&line("172800")), [("ok", "Last backup 2 days ago")]);
    // more digits than any number holds: still a line, never a panic
    assert_eq!(line(&"9".repeat(60)).len(), 1);
    assert!(line("-").is_empty());
    assert!(line("").is_empty());
    assert!(facts_of(0, "backup\tnew\t-\n", false).is_empty());
}

#[test]
fn the_first_line_of_a_name_counts_and_short_rows_are_left_out() {
    let out = "instances\t1\t2\ninstances\t5\t6\nsmart\t0\t \nbackup\tok\n";
    assert_eq!(
        texts(&facts_of(0, out, false)),
        [("ok", "1 of 2 instances running")]
    );
    assert!(facts_of(0, "instances\t3\n", false).is_empty());
}

#[test]
fn a_failed_status_without_facts_says_it_is_not_available() {
    assert_eq!(
        texts(&facts_of(1, "", false)),
        [("off", "Status is not available right now")]
    );
    assert!(facts_of(0, "", false).is_empty());
    assert_eq!(facts_of(1, "backup\tfailed\n", false).len(), 1);
}

/// A state database whose live document `status` printed `out` with the exit code 0.
fn database(dir: &std::path::Path, out: &str) -> PathBuf {
    let path = dir.join("state.db");
    let connection = rusqlite::Connection::open(&path).expect("open");
    connection
        .execute_batch(
            "CREATE TABLE live (topic TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL, rc INTEGER NOT NULL DEFAULT 0);",
        )
        .expect("table");
    connection
        .execute(
            "INSERT INTO live (topic, payload, updated) VALUES ('status', ?1, 1)",
            [out],
        )
        .expect("row");
    path
}

#[test]
fn the_stored_status_is_read_without_the_command() {
    let dir = std::env::temp_dir().join(format!("hobnix-facts-stored-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (host, changes) = host(Some((0, "instances\t9\t9\n")));
    let facts = Facts::new(
        database(&dir, "instances\t3\t4\n"),
        Duration::from_mins(1),
        host,
    );
    assert_eq!(
        texts(&facts.get(false)),
        [("ok", "3 of 4 instances running")]
    );
    assert!(changes.calls().is_empty());
    std::fs::remove_dir_all(&dir).unwrap_or_default();
}

#[test]
fn an_empty_stored_status_falls_back_to_the_command() {
    let dir = std::env::temp_dir().join(format!("hobnix-facts-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (host, changes) = host(Some((0, "instances\t9\t9\n")));
    let facts = Facts::new(database(&dir, ""), Duration::from_mins(1), host);
    assert_eq!(
        texts(&facts.get(false)),
        [("ok", "9 of 9 instances running")]
    );
    assert_eq!(changes.calls(), ["overview_status"]);
    std::fs::remove_dir_all(&dir).unwrap_or_default();
}

#[test]
fn without_a_stored_status_the_command_is_run_and_its_answer_reused() {
    let (host, changes) = host(Some((0, "instances\t3\t4\n")));
    let facts = Facts::new(
        PathBuf::from("/nonexistent/state.db"),
        Duration::from_mins(1),
        host,
    );
    assert_eq!(
        texts(&facts.get(false)),
        [("ok", "3 of 4 instances running")]
    );
    assert_eq!(
        texts(&facts.get(false)),
        [("ok", "3 of 4 instances running")]
    );
    assert_eq!(changes.calls(), ["overview_status"]);
}

#[test]
fn a_status_that_does_not_come_is_not_available_and_is_asked_again() {
    let (silent, _) = host(None);
    let facts = Facts::new(
        PathBuf::from("/nonexistent/state.db"),
        Duration::from_mins(1),
        silent,
    );
    assert_eq!(
        texts(&facts.get(false)),
        [("off", "Status is not available right now")]
    );
    let (empty_host, changes) = host(Some((0, "")));
    let empty = Facts::new(
        PathBuf::from("/nonexistent/state.db"),
        Duration::from_mins(1),
        empty_host,
    );
    assert!(empty.get(false).is_empty());
    assert!(empty.get(false).is_empty());
    assert_eq!(changes.calls(), ["overview_status", "overview_status"]);
}
