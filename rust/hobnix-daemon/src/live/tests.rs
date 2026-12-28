use super::shared;
use super::*;
use hobnix_core::live::rules::{Pacing, Request};
use hobnix_core::live::topics::Topic;
use hobnix_core::system::fake::{Changes, FakeIncus, FakeKernel, FakeScripts, FakeSystemd};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// A state database as `state-db.py` leaves it, as far as the writer looks at it.
fn database(path: &std::path::Path) {
    let connection = Connection::open(path).expect("open");
    connection
        .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .expect("wal");
    connection.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL DEFAULT 0);
         PRAGMA user_version=2; INSERT INTO meta VALUES ('oldest_writer', '2');",
    )
    .expect("schema");
}

/// The settings of a collector whose files are in `dir`, and which reads again without a gap.
fn settings_in(dir: &std::path::Path) -> Settings {
    Settings {
        database: dir.join("state.db"),
        locked_marker: dir.join("locked"),
        topics_file: dir.join("topics.tsv"),
        collected_file: dir.join("reads.tsv"),
        event_topics_file: dir.join("events.tsv"),
        load_file: dir.join("live-load.json"),
        web_socket: dir.join("live.sock"),
        parallel: 4,
        beat_every: Duration::from_secs(1),
        watch_every: Duration::from_secs(1),
        window: Duration::from_mins(1),
        pacing: Pacing {
            min_gap: 0.0,
            any_gap: 0.0,
            ..Pacing::default()
        },
    }
}

struct Bench {
    dir: PathBuf,
    shared: Arc<Shared>,
    changes: Changes,
    /// What the fake lists as extension packages.
    fake: Arc<std::sync::Mutex<Option<String>>>,
}

const TABLE: &str = "status\tmonitor status\t5\n\
                     pools\tpool list\t5\tskip\n\
                     gate\tgate list\t5\trun\tgateway\n\
                     disks\tmonitor disks\t5\trun\t-\tdisks\n\
                     lazy\tlazy x\t5\trun\t-\tany\n";

impl Bench {
    fn new(name: &str, scripts: FakeScripts) -> Bench {
        Bench::with_table(name, scripts, TABLE)
    }

    fn with_table(name: &str, scripts: FakeScripts, table: &str) -> Bench {
        Bench::build(name, scripts, table, FakeIncus::default(), BTreeMap::new())
    }

    fn build(
        name: &str,
        scripts: FakeScripts,
        table: &str,
        incus: FakeIncus,
        events: BTreeMap<String, Vec<String>>,
    ) -> Bench {
        let dir = hobnix_core::temp::unique_dir(&format!("hobnixd-live-{name}"));
        std::fs::remove_dir_all(&dir).unwrap_or_default();
        std::fs::create_dir_all(&dir).expect("dir");
        database(&dir.join("state.db"));
        let settings = settings_in(&dir);
        let store = LiveStore::open(&settings.database, None).expect("store");
        let changes = scripts.changes.clone();
        let fake = Arc::clone(&scripts.extension_list);
        let host = Arc::new(
            Host::with(
                Box::new(FakeSystemd::default()),
                Box::new(FakeKernel::default()),
                Box::new(scripts),
            )
            .with_incus(Box::new(incus)),
        );
        let table = topics::parse(table).expect("table");
        let shared = Arc::new(
            Shared::new(settings, table, store, host, Journal::new(Level::Error))
                .with_events(events),
        );
        Bench {
            dir,
            shared,
            changes,
            fake,
        }
    }

    fn topic(&self, name: &str) -> Topic {
        self.shared.topic(name).expect("a topic of the table")
    }

    async fn collect(&self, name: &str) -> bool {
        read::collect(&self.shared, &self.topic(name))
            .await
            .expect("collect")
    }

    fn document(&self, name: &str) -> Option<hobnix_core::db::live_store::Document> {
        self.shared.books().docs.get(name).cloned()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap_or_default();
    }
}

fn scripts(reads: Vec<(&'static str, i32, &'static str, &'static str)>) -> FakeScripts {
    FakeScripts {
        live_reads: reads,
        ..FakeScripts::default()
    }
}

#[tokio::test]
async fn a_read_writes_a_document_once_and_a_same_read_writes_nothing() {
    let bench = Bench::new("same", scripts(vec![("monitor status", 0, "ok\n", "")]));
    assert!(bench.collect("status").await);
    let first = bench.document("status").expect("document");
    assert_eq!(
        (first.payload.as_str(), first.generation, first.rc),
        ("ok\n", 1, 0)
    );
    assert!(!bench.collect("status").await);
    assert_eq!(bench.document("status").expect("document").generation, 1);
    let counters = bench.shared.store().counters().expect("counters");
    assert_eq!(counters["live:status"].0, 1);
    assert_eq!(bench.shared.books().counts.docs, 1);
}

#[tokio::test]
async fn a_failure_is_one_event_and_the_document_keeps_its_output() {
    let bench = Bench::new("fail", scripts(vec![("monitor disks", 3, "", "no\ndisk")]));
    assert!(!bench.collect("disks").await);
    assert!(!bench.collect("disks").await);
    let doc = bench.document("disks").expect("document");
    assert_eq!(
        (doc.rc, doc.err.as_deref(), doc.generation),
        (3, Some("no disk"), 0)
    );
    let events: Vec<String> = bench
        .changes
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("emit_event"))
        .collect();
    assert_eq!(
        events,
        ["emit_event live.collector-failed disks live state 'disks' failed (rc 3): no disk - -"]
    );
    assert!(bench.shared.books().failing.contains("disks"));
    assert_eq!(bench.shared.books().counts.fails, 1);
}

#[tokio::test]
async fn a_locked_storage_skips_a_skip_topic_and_a_capability_that_is_off_skips_its_topic() {
    let mut fake = scripts(vec![
        ("pool list", 0, "p\n", ""),
        ("gate list", 0, "g\n", ""),
    ]);
    fake.capabilities_off = vec!["gateway"];
    let bench = Bench::new("skip", fake);
    std::fs::write(bench.dir.join("locked"), "").expect("marker");
    assert!(!bench.collect("pools").await);
    assert!(!bench.collect("gate").await);
    assert!(
        bench
            .changes
            .calls()
            .iter()
            .all(|call| !call.starts_with("live_read"))
    );
    std::fs::remove_file(bench.dir.join("locked")).expect("unlock");
    assert!(bench.collect("pools").await);
}

#[tokio::test]
async fn a_refresh_wakes_the_topics_of_a_group_and_the_soft_ones_of_any() {
    let bench = Bench::new("refresh", scripts(vec![]));
    assert_eq!(
        bench
            .shared
            .refresh(&Request::Group("disks".to_string()), None),
        ["disks", "lazy"]
    );
    {
        let books = bench.shared.books();
        assert!(books.soft.contains("lazy") && !books.soft.contains("disks"));
    }
    assert_eq!(
        bench
            .shared
            .refresh(&Request::Topic("status".to_string()), None),
        ["status"]
    );
    assert!(
        bench
            .shared
            .refresh(&Request::Topic("ghost".to_string()), None)
            .is_empty()
    );
}

#[tokio::test]
async fn the_collector_reads_every_topic_beats_and_stops_on_the_shutdown() {
    let reads = vec![
        ("monitor status", 0, "ok\n", ""),
        ("pool list", 0, "p\n", ""),
        ("monitor disks", 0, "d\n", ""),
        ("lazy x", 0, "l\n", ""),
        ("gate list", 0, "g\n", ""),
    ];
    let bench = Bench::new("run", scripts(reads));
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(run(Arc::clone(&bench.shared), token));
    let mut waited = 0;
    while bench.shared.books().docs.len() < 5 && waited < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    assert_eq!(bench.shared.books().docs.len(), 5);
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    let connection = Connection::open(bench.dir.join("state.db")).expect("open");
    let beats: i64 = connection
        .query_row(
            "SELECT beats FROM heartbeat WHERE name = 'hs-live'",
            [],
            |row| row.get(0),
        )
        .expect("beat");
    assert!(beats >= 1);
}

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..100 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the condition did not come true");
}

mod load_file;
mod packages;
mod refresh_path;
mod starting;
mod watching;
