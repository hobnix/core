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
    let c = Connection::open(path).expect("open");
    c.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .expect("wal");
    c.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL DEFAULT 0);
         PRAGMA user_version=2; INSERT INTO meta VALUES ('oldest_writer', '2');",
    )
    .expect("schema");
}

struct Bench {
    dir: PathBuf,
    shared: Arc<Shared>,
    changes: Changes,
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
        let dir = std::env::temp_dir().join(format!("hobnixd-live-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).unwrap_or_default();
        std::fs::create_dir_all(&dir).expect("dir");
        database(&dir.join("state.db"));
        let settings = Settings {
            database: dir.join("state.db"),
            locked_marker: dir.join("locked"),
            topics_file: dir.join("topics.tsv"),
            collected_file: dir.join("reads.tsv"),
            event_topics_file: dir.join("events.tsv"),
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
        };
        let store = LiveStore::open(&settings.database, None).expect("store");
        let changes = scripts.changes.clone();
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
        }
    }

    fn topic(&self, name: &str) -> Topic {
        self.shared
            .topics()
            .iter()
            .find(|t| t.name == name)
            .cloned()
            .expect("topic")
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
    let c = Connection::open(bench.dir.join("state.db")).expect("open");
    let beats: i64 = c
        .query_row(
            "SELECT beats FROM heartbeat WHERE name = 'hs-live'",
            [],
            |r| r.get(0),
        )
        .expect("beat");
    assert!(beats >= 1);
}

const CHAIN: &str = "status\tmonitor status\t5\n\
                     dep\tdep x\t5\trun\t-\t-\tstatus\n\
                     dep2\tdep2 x\t5\trun\t-\t-\tdep\n\
                     other\tother x\t5\n\
                     demand\tdemand x\t60\trun\t-\t-\t-\t-\tidle:600\n";

fn chain_reads() -> FakeScripts {
    scripts(vec![
        ("monitor status", 0, "s\n", ""),
        ("dep x", 0, "d\n", ""),
        ("dep2 x", 0, "d2\n", ""),
        ("other x", 0, "o\n", ""),
        ("demand x", 0, "m\n", ""),
    ])
}

fn reads_of(bench: &Bench, words: &str) -> usize {
    let call = format!("live_read {words}");
    bench.changes.calls().iter().filter(|c| **c == call).count()
}

#[tokio::test]
async fn a_new_generation_wakes_a_wave_that_reads_the_dependents_in_order() {
    let bench = Bench::with_table("wave", chain_reads(), CHAIN);
    assert!(bench.collect("status").await);
    bench.shared.changed("status");
    bench.shared.changed("other");
    let roots = bench.shared.take_pending();
    assert_eq!(
        roots.iter().map(String::as_str).collect::<Vec<_>>(),
        ["status"]
    );
    let (_stop, mut token) = watch::channel(false);
    assert!(wave::wave(&bench.shared, roots.clone(), &mut token).await);
    assert!(bench.document("dep").is_some() && bench.document("dep2").is_some());
    assert!(bench.document("other").is_none());
    // the dependent read the same again is no new generation, so it does not spread further
    assert!(wave::wave(&bench.shared, roots, &mut token).await);
    assert_eq!(
        (reads_of(&bench, "dep x"), reads_of(&bench, "dep2 x")),
        (2, 1)
    );
}

#[tokio::test]
async fn the_counters_wake_a_known_topic_after_the_baseline() {
    let bench = Bench::with_table("counters", chain_reads(), CHAIN);
    let c = Connection::open(bench.dir.join("state.db")).expect("open");
    c.execute("INSERT INTO topics VALUES ('status', 1, 100)", [])
        .expect("insert");
    assert!(counters::look(&bench.shared).await.is_empty());
    c.execute_batch(
        "UPDATE topics SET gen = 2, time = 200 WHERE topic = 'status';
         INSERT INTO topics VALUES ('live:status', 1, 200), ('ghost', 1, 200), ('reads:x', 1, 200);",
    )
    .expect("count up");
    assert_eq!(counters::look(&bench.shared).await, ["status"]);
    assert_eq!(bench.shared.books().triggers.get("status"), Some(&200_000));
    assert!(counters::look(&bench.shared).await.is_empty());
}

#[tokio::test]
async fn a_lease_wakes_a_demand_topic_once_and_idle_topics_are_passed_by_a_group() {
    let bench = Bench::with_table("lease", chain_reads(), CHAIN);
    counters::lease_round(&bench.shared).await;
    let wake = bench
        .shared
        .wake_of("demand")
        .map(Arc::clone)
        .expect("wake");
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_err()
    );
    let until = hobnix_core::jobs::now_whole_seconds() + 30;
    let c = Connection::open(bench.dir.join("state.db")).expect("open");
    c.execute("INSERT INTO demand VALUES ('demand', ?1)", [until])
        .expect("lease");
    counters::lease_round(&bench.shared).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_ok()
    );
    counters::lease_round(&bench.shared).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_delay_from_the_trigger_to_the_new_generation_is_recorded() {
    let bench = Bench::with_table("delay", chain_reads(), CHAIN);
    let since = shared::now_millis() - 250;
    bench
        .shared
        .refresh(&Request::Topic("status".to_string()), Some(since));
    assert!(bench.collect("status").await);
    let c = Connection::open(bench.dir.join("state.db")).expect("open");
    let (count, last): (i64, i64) = c
        .query_row(
            "SELECT ms_n, ms_last FROM live_delay WHERE topic = 'status'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("delay");
    assert_eq!(count, 1);
    assert!(last >= 250);
    // an unchanged read has no delay to show, and the trigger is used up
    bench
        .shared
        .refresh(&Request::Topic("status".to_string()), None);
    assert!(!bench.collect("status").await);
    assert!(bench.shared.books().triggers.is_empty());
}

const WATCHED: &str = "ctl\tct x\t5\trun\t-\tinstances\n\
                       started\tst x\t5\n\
                       dk\tdk x\t5\n";

fn lifecycle(action: &str, name: &str) -> String {
    format!(
        r#"{{"type":"lifecycle","metadata":{{"action":"{action}","source":"/1.0/instances/{name}","context":{{}}}}}}"#
    )
}

fn watch_bench(name: &str, fake: FakeScripts, incus: FakeIncus) -> Bench {
    let events = BTreeMap::from([
        ("ct.started".to_string(), vec!["started".to_string()]),
        ("docker.changed".to_string(), vec!["dk".to_string()]),
    ]);
    Bench::build(name, fake, WATCHED, incus, events)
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

#[tokio::test]
async fn the_incus_watcher_refreshes_what_an_event_names_and_writes_four_facts_once() {
    let incus = FakeIncus::following(vec![
            lifecycle("instance-started", "web"),
            lifecycle("instance-started", "web"),
            lifecycle("instance-renamed", "web"),
            r#"{"type":"lifecycle","metadata":{"action":"image-created","source":"/1.0/images/x"}}"#.to_string(),
            "incus: a message that is no event".to_string(),
        ], vec![]);
    let bench = watch_bench("incus-watch", scripts(vec![]), incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Incus,
        token,
    ));
    until(|| {
        let books = bench.shared.books();
        books.triggers.contains_key("started") && books.triggers.contains_key("ctl")
    })
    .await;
    until(|| {
        bench
            .changes
            .calls()
            .iter()
            .any(|call| call.starts_with("emit_event ct.started"))
    })
    .await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    let written: Vec<String> = bench
        .changes
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("emit_event"))
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(
        written[0].starts_with("emit_event ct.started web web started - {"),
        "{}",
        written[0]
    );
    assert!(
        written[0].contains(r#""action":"instance-started""#)
            && written[0].contains(r#""project":"default""#)
    );
}

#[tokio::test]
async fn the_docker_watcher_refreshes_the_topics_of_its_named_event() {
    let incus = FakeIncus::following(
        vec![],
        vec![r#"{"Type":"container","Action":"start"}"#.to_string()],
    );
    let bench = watch_bench("docker-watch", scripts(vec![]), incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Docker,
        token,
    ));
    until(|| bench.shared.books().triggers.contains_key("dk")).await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    assert!(!bench.shared.books().triggers.contains_key("ctl"));
}

#[tokio::test]
async fn a_watcher_whose_capability_is_off_follows_nothing_and_stops_at_once() {
    let mut fake = scripts(vec![]);
    fake.capabilities_off = vec!["docker"];
    let incus = FakeIncus::following(vec![], vec![r#"{"a":1}"#.to_string()]);
    let bench = watch_bench("docker-off", fake, incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Docker,
        token,
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(bench.shared.books().triggers.is_empty());
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
}
