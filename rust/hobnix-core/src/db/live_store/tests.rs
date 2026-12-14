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
    let connection = Connection::open(dir.0.join("state.db")).expect("open");
    connection
        .query_row(query, [], |row| row.get::<_, String>(0))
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
    let connection = Connection::open(dir.0.join("state.db")).expect("open");
    connection
        .execute("INSERT INTO demand VALUES ('status', 100), ('old', 10)", [])
        .expect("insert");
    let demand = store.demand(50).expect("demand");
    assert_eq!(demand.len(), 1);
    assert_eq!(demand["status"], 100);
}

const DRIVER: &str = r#"
import importlib.util, sys, json
spec = importlib.util.spec_from_file_location("sdb", sys.argv[1]); m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
c = m.live_open()
if sys.argv[2] == "ops":
    m.live_put(c, "status", "a\n", 0, 5, "hs", 10, 1000)
    m.live_put(c, "status", "b\n", 1, 6, "hs", 12, 1000)
    m.live_fail(c, "status", 2, 7, "boom", "hs", 12, 1000)
    m.live_fail(c, "fresh", 3, 8, "no", "x", 4, 1000)
    m.live_put(c, "unicode", "äß\n", 0, 1, "hs", 10, 1000)
    m.live_delete(c, "unicode")
    for n in (3, 9, 1):
        m.live_delay_put(c, "status", n, 1000)
    m.live_delay_put(c, "status", -5, 1000, True)
    m.live_beat(c, "hs-live", 5, 900, 1000, {"beats": 2, "docs": 3, "fails": 1, "bytes": 9, "slow": 0, "wait_ms": 4}, None)
out = {}
for table, key in (("live", "topic"), ("topics", "topic"), ("heartbeat", "name"), ("live_delay", "topic")):
    out[table] = [list(r) for r in c.execute("SELECT * FROM %s ORDER BY %s" % (table, key))]
print(json.dumps(out))
"#;

/// The operations of `DRIVER` in mode `ops`, through `LiveStore`.
fn rust_operations(path: &std::path::Path) {
    let mut store = LiveStore::open(path, None).expect("open");
    let go = |rc, millis, ttl| Run {
        rc,
        millis,
        source: "hs",
        ttl,
        now: 1000,
    };
    store.put("status", "a\n", go(0, 5, 10)).expect("put");
    store.put("status", "b\n", go(1, 6, 12)).expect("put");
    store.fail("status", "boom", go(2, 7, 12)).expect("fail");
    store
        .fail(
            "fresh",
            "no",
            Run {
                source: "x",
                ..go(3, 8, 4)
            },
        )
        .expect("fail");
    store
        .put("unicode", "ä\u{df}\n", go(0, 1, 10))
        .expect("put");
    store.delete("unicode").expect("delete");
    for n in [3, 9, 1] {
        store
            .delay("status", n, 1000, DelaySource::Collector)
            .expect("delay");
    }
    store
        .delay("status", -5, 1000, DelaySource::Browser)
        .expect("delay");
    let counts = Counts {
        beats: 2,
        docs: 3,
        fails: 1,
        bytes: 9,
        slow: 0,
        wait_ms: 4,
    };
    store
        .beat("hs-live", 5, 900, 1000, counts, None)
        .expect("beat");
}

/// The same operations through `state-db.py` on one database and through `LiveStore` on another: every row of the five tables is equal.
#[test]
fn the_rows_are_those_state_db_py_writes() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/state-db.py");
    let python = |db: &std::path::Path, mode: &str| -> Option<String> {
        let output = std::process::Command::new("python3")
            .args(["-I", "-c", DRIVER, script, mode])
            .env("HS_STATE_DB", db)
            .env("HS_NOW", "1000")
            .env("HS_RUN_DIR", db.parent()?)
            .output()
            .ok()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let dir = TempDir::new("live-parity");
    let (left, right) = (dir.0.join("python.db"), dir.0.join("rust.db"));
    if python(&left, "init").is_none() {
        return; // no python3 here
    }
    python(&right, "init");
    rust_operations(&right);
    // the Python run on the first database does the same; both are then dumped by Python, so the comparison is one text
    let expected = python(&left, "ops").expect("python");
    let found = python(&right, "dump").expect("python");
    assert_eq!(found, expected);
}
