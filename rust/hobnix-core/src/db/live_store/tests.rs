use super::*;
use crate::db::tests::{TempDir, make};
use rusqlite::Connection;

fn run(rc: i64, millis: i64, now: i64) -> Run<'static> {
    Run {
        rc,
        millis,
        source: "hs",
        ttl: 10,
        now,
    }
}

const TOPICS: &str = "CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL DEFAULT 0);";

fn store(name: &str) -> (TempDir, LiveStore) {
    let dir = TempDir::new(name);
    let path = dir.0.join("state.db");
    make(&path, "WAL", TOPICS);
    let store = LiveStore::open(&path, None).expect("open");
    (dir, store)
}

fn sql_text(dir: &TempDir, query: &str) -> String {
    let c = Connection::open(dir.0.join("state.db")).expect("open");
    c.query_row(query, [], |row| row.get::<_, String>(0))
        .expect("query")
}

#[test]
fn the_schema_is_the_text_of_state_db_py() {
    let python = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/state-db.py"
    ))
    .expect("state-db.py");
    let squash = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let python = squash(&python);
    let live = squash(
        LIVE_SCHEMA
            .split_once("CREATE TABLE IF NOT EXISTS demand")
            .expect("demand")
            .0,
    );
    assert!(
        python.contains(&live),
        "LIVE_SCHEMA differs from scripts/state-db.py"
    );
    assert!(python.contains(
        "CREATE TABLE IF NOT EXISTS demand (topic TEXT PRIMARY KEY, until INTEGER NOT NULL);"
    ));
}

#[test]
fn a_put_counts_the_generation_and_the_topic_up() {
    let (dir, mut store) = store("live-put");
    assert_eq!(store.put("status", "a\n", run(0, 5, 100)).expect("put"), 1);
    assert_eq!(store.put("status", "b\n", run(0, 6, 105)).expect("put"), 2);
    let docs = store.load().expect("load");
    let doc = &docs["status"];
    assert_eq!(
        (doc.payload.as_str(), doc.generation, doc.updated),
        ("b\n", 2, 105)
    );
    assert_eq!(store.counters().expect("counters")["live:status"], (2, 105));
    assert_eq!(
        sql_text(&dir, "SELECT src FROM live WHERE topic='status'"),
        "hs"
    );
}

#[test]
fn a_failure_keeps_the_document_and_a_put_clears_it() {
    let (_dir, mut store) = store("live-fail");
    store.put("disks", "x", run(0, 1, 100)).expect("put");
    store.fail("disks", "boom", run(3, 2, 110)).expect("fail");
    let doc = store.load().expect("load")["disks"].clone();
    assert_eq!(
        (doc.payload.as_str(), doc.generation, doc.updated),
        ("x", 1, 100)
    );
    assert_eq!(
        (doc.rc, doc.err.as_deref(), doc.ts_err),
        (3, Some("boom"), Some(110))
    );
    assert_eq!(store.counters().expect("counters")["live:disks"].0, 1);
    store.put("disks", "y", run(0, 1, 120)).expect("put");
    let healed = store.load().expect("load")["disks"].clone();
    assert_eq!(
        (healed.err, healed.ts_err, healed.generation),
        (None, None, 2)
    );
    // a failure of a topic with no document
    store.fail("new", "e", run(1, 1, 130)).expect("fail");
    let fresh = store.load().expect("load")["new"].clone();
    assert_eq!(
        (fresh.payload.as_str(), fresh.generation, fresh.updated),
        ("", 0, 0)
    );
    store.delete("new").expect("delete");
    assert!(!store.load().expect("load").contains_key("new"));
}

#[test]
fn delay_samples_keep_the_last_twenty() {
    let (dir, mut store) = store("live-delay");
    for n in 0..25 {
        store
            .delay("status", n, 200 + n, DelaySource::Collector)
            .expect("delay");
    }
    store
        .delay("status", 7, 300, DelaySource::Browser)
        .expect("delay");
    store
        .delay("status", -4, 301, DelaySource::Browser)
        .expect("delay");
    let recent = sql_text(
        &dir,
        "SELECT ms_recent FROM live_delay WHERE topic='status'",
    );
    assert_eq!(recent.split(',').count(), 20);
    assert!(recent.ends_with(",24"));
    assert_eq!(
        sql_text(
            &dir,
            "SELECT ms_worst||'/'||ms_n||'/'||ms_last FROM live_delay"
        ),
        "24/25/24"
    );
    assert_eq!(
        sql_text(
            &dir,
            "SELECT web_recent||'/'||web_worst||'/'||web_n FROM live_delay"
        ),
        "7,0/7/2"
    );
}

#[test]
fn the_beat_and_the_demand_rows() {
    let (dir, mut store) = store("live-beat");
    let counts = Counts {
        beats: 2,
        docs: 3,
        fails: 1,
        bytes: 40,
        slow: 0,
        wait_ms: 9,
    };
    store
        .beat("hs-live", 5, 50, 60, counts, Some(4))
        .expect("beat");
    store
        .beat("hs-live", 5, 50, 65, counts, None)
        .expect("beat");
    assert_eq!(
        sql_text(
            &dir,
            "SELECT time||'/'||docs||'/'||wait_ms||'/'||ifnull(read,'null') FROM heartbeat"
        ),
        "65/3/9/null"
    );
    let c = Connection::open(dir.0.join("state.db")).expect("open");
    c.execute("INSERT INTO demand VALUES ('status', 100), ('old', 10)", [])
        .expect("insert");
    let demand = store.demand(50).expect("demand");
    assert_eq!(demand.len(), 1);
    assert_eq!(demand["status"], 100);
}
