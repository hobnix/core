use super::*;
use crate::db::tests::TempDir;
use serde_json::json;
use std::fmt::Write as _;
use std::path::PathBuf;

fn database(dir: &TempDir, sql: &str) -> PathBuf {
    let path = dir.0.join("state.db");
    let connection = Connection::open(&path).expect("open");
    connection.execute_batch(sql).expect("sql");
    path
}

const LOG: &str = "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT, text TEXT,
  source TEXT NOT NULL DEFAULT 'storage', level TEXT NOT NULL DEFAULT 'info', payload TEXT, v INTEGER NOT NULL DEFAULT 1);";

fn log_of(dir: &TempDir, ids: &[i64]) -> PathBuf {
    let mut inserts = String::new();
    for id in ids {
        write!(
            inserts,
            "INSERT INTO events (id, time, kind, subject, text, payload) VALUES ({id}, {id}0, 'disk.x', NULL, 'one', '{{\"n\": {id}}}');"
        )
        .expect("a string takes it");
    }
    database(dir, &format!("{LOG}{inserts}"))
}

#[test]
fn counters_are_read_and_nothing_is_nothing() {
    let dir = TempDir::new("events-counters");
    let missing = dir.0.join("state.db");
    assert!(read_counters(&missing).expect("none").is_empty());
    assert!(!missing.exists());
    let no_table = database(&dir, "CREATE TABLE meta (key TEXT);");
    assert!(read_counters(&no_table).expect("no table").is_empty());
    let path = database(
        &dir,
        "CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL, time INTEGER);
         INSERT INTO topics VALUES ('live:status', 4, 1), ('reads:x', 2, 1);",
    );
    let counters = read_counters(&path).expect("read");
    assert_eq!(counters.get("live:status"), Some(&4));
    assert_eq!(counters.len(), 2);
}

#[test]
fn the_heartbeat_is_the_row_of_hs_live() {
    let dir = TempDir::new("events-heartbeat");
    assert_eq!(read_heartbeat(&dir.0.join("state.db")).expect("none"), None);
    let path = database(
        &dir,
        "CREATE TABLE heartbeat (name TEXT PRIMARY KEY, time INTEGER NOT NULL, every INTEGER NOT NULL);
         INSERT INTO heartbeat VALUES ('other', 1, 1), ('hs-live', 100, 15);",
    );
    assert_eq!(
        read_heartbeat(&path).expect("read"),
        Some(Heartbeat {
            time: 100,
            every: 15
        })
    );
}

#[test]
fn rows_after_an_id_come_oldest_first_with_their_payload() {
    let dir = TempDir::new("events-rows");
    let path = log_of(&dir, &[1, 2, 3]);
    assert_eq!(newest_event_id(&path).expect("newest"), Some(3));
    let EventsAfter::Rows(rows) = read_events_after(&path, 1, DEFAULT_ROWS, false).expect("rows")
    else {
        panic!("rows");
    };
    assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), [2, 3]);
    let first = rows.first().expect("row");
    assert_eq!(first.subject, "");
    assert_eq!(first.text, "one");
    assert_eq!(first.payload, Some(json!({"n": 2})));
    assert_eq!(first.source, "storage");
}

#[test]
fn a_gap_that_is_not_served_is_a_resync_for_a_stream_that_comes_back() {
    let dir = TempDir::new("events-resync");
    let path = log_of(&dir, &[10, 11, 12, 13]);
    let served =
        |after: i64, limit: usize| read_events_after(&path, after, limit, true).expect("read");
    // older than the oldest kept row, newer than the newest, and more rows behind than the limit
    assert_eq!(served(5, 100), EventsAfter::Resync);
    assert_eq!(served(14, 100), EventsAfter::Resync);
    assert_eq!(served(10, 2), EventsAfter::Resync);
    // 9 is just before the oldest row: no gap
    assert!(matches!(served(9, 100), EventsAfter::Rows(rows) if rows.len() == 4));
    assert!(matches!(served(12, 100), EventsAfter::Rows(rows) if rows.len() == 1));
    // a first connection (no id) is never a resync
    assert!(matches!(
        read_events_after(&path, 0, 2, true).expect("read"),
        EventsAfter::Rows(rows) if rows.len() == 2
    ));
}

#[test]
fn no_log_is_a_resync_only_for_an_id_that_was_there() {
    let dir = TempDir::new("events-nolog");
    let path = dir.0.join("state.db");
    assert_eq!(
        read_events_after(&path, 7, 10, true).expect("read"),
        EventsAfter::Resync
    );
    assert_eq!(
        read_events_after(&path, 0, 10, true).expect("read"),
        EventsAfter::Rows(Vec::new())
    );
    assert_eq!(newest_event_id(&path).expect("none"), None);
}

#[test]
fn a_file_that_is_no_database_is_an_error() {
    let dir = TempDir::new("events-junk");
    let path = dir.0.join("state.db");
    std::fs::write(&path, "not a database, just some text that is long enough").expect("write");
    assert!(read_counters(&path).is_err());
    assert!(read_heartbeat(&path).is_err());
    assert!(read_events_after(&path, 0, 1, false).is_err());
}
