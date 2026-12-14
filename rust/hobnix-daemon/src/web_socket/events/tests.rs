//! The hub with a temporary state database: what a stream is told, and what it is not.

use super::*;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// An empty folder that goes away with the value.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("hobnixd-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&path).unwrap_or_default();
        std::fs::create_dir_all(&path).expect("temp dir");
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap_or_default();
    }
}

struct World {
    dir: TempDir,
    hub: Arc<EventHub>,
    cleared: Arc<AtomicUsize>,
}

fn world(name: &str) -> World {
    let dir = TempDir::new(name);
    let cleared = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&cleared);
    let settings = HubSettings {
        state_db: dir.0.join("state.db"),
        settings_dir: dir.0.join("settings"),
    };
    let hub = EventHub::new(
        settings,
        Box::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
    );
    World { dir, hub, cleared }
}

impl World {
    fn sql(&self, sql: &str) {
        Connection::open(self.dir.0.join("state.db"))
            .expect("open")
            .execute_batch(sql)
            .expect("sql");
    }

    fn open(&self, topics: &[&str]) -> Stream {
        let set =
            (!topics.is_empty()).then(|| topics.iter().map(|topic| (*topic).to_owned()).collect());
        self.hub.open(set, "", "").expect("open")
    }
}

const NOW: Duration = Duration::from_millis(1);

fn changed(topic: &str, generation: i64) -> Item {
    Item::Changed {
        topic: topic.to_owned(),
        generation,
    }
}

fn all(stream: &Stream) -> Vec<Item> {
    std::iter::from_fn(|| stream.next(NOW)).collect()
}

#[test]
fn only_32_streams_are_open_at_once_and_a_dropped_one_makes_room() {
    let world = world("hub-limit");
    let open: Vec<Stream> = (0..MAX_STREAMS)
        .map(|_| world.hub.open(None, "", "").expect("room"))
        .collect();
    assert!(world.hub.open(None, "", "").is_none());
    drop(open);
    assert_eq!(world.hub.open_count(), 0);
    assert!(world.hub.open(None, "", "").is_some());
}

#[test]
fn a_changed_goes_only_to_the_streams_that_want_the_topic() {
    let world = world("hub-filter");
    let disks = world.open(&["disks"]);
    let star = world.open(&["*"]);
    let everything = world.hub.open(None, "", "").expect("open");
    world.hub.feed(&changed("shares", 1));
    world.hub.feed(&Item::Down);
    assert_eq!(all(&disks), [Item::Down]);
    assert_eq!(all(&star), [changed("shares", 1), Item::Down]);
    assert_eq!(all(&everything), [changed("shares", 1), Item::Down]);
}

#[test]
fn a_stream_that_falls_behind_is_emptied_and_told_to_resync() {
    let world = world("hub-full");
    let slow = world.open(&["*"]);
    for generation in 0..300 {
        world.hub.feed(&changed("disks", generation));
    }
    let held = all(&slow);
    assert_eq!(held.first(), Some(&Item::Resync));
    assert!(held.len() <= 256);
}

/// What a stream was told but the collector going down: the first look at a database without a heartbeat says `down`, as web-serve.py does.
fn news(stream: &Stream) -> Vec<Item> {
    all(stream)
        .into_iter()
        .filter(|item| *item != Item::Down)
        .collect()
}

const TOPICS: &str =
    "CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL, time INTEGER);";

#[test]
fn the_first_read_of_the_counters_is_the_baseline_and_a_moved_one_is_news() {
    let world = world("hub-counters");
    world.sql(&format!(
        "{TOPICS} INSERT INTO topics VALUES ('live:disks', 1, 1), ('reads:x', 1, 1), ('hook', 1, 1);"
    ));
    let stream = world.open(&["*"]);
    world.hub.poll(100);
    assert!(news(&stream).is_empty());
    world.sql("UPDATE topics SET gen = 2;");
    world.hub.poll(101);
    // `live:disks` is told by the name a page knows; `reads:x` is an event only and keeps the cache; `hook` is a change made outside
    let mut told = news(&stream);
    told.sort_by_key(|item| format!("{item:?}"));
    assert_eq!(
        told,
        [
            changed("disks", 2),
            changed("hook", 2),
            changed("reads:x", 2)
        ]
    );
    assert_eq!(world.cleared.load(Ordering::SeqCst), 1);
}

#[test]
fn a_counter_that_a_live_topic_answers_is_one_event_and_a_live_move_keeps_the_cache() {
    let world = world("hub-live");
    world.sql(&format!(
        "{TOPICS} INSERT INTO topics VALUES ('live:status', 1, 1), ('status', 1, 1);"
    ));
    let stream = world.open(&["*"]);
    world.hub.poll(100);
    world.sql("UPDATE topics SET gen = 2 WHERE topic = 'status';");
    world.hub.poll(101);
    assert!(news(&stream).is_empty(), "the answer comes as live:status");
    world.sql("UPDATE topics SET gen = 3 WHERE topic = 'live:status';");
    world.hub.poll(102);
    assert_eq!(news(&stream), [changed("status", 3)]);
    // the plain counter did move (a change made outside the web), so the cache was cleared once; the live one did not clear it again
    assert_eq!(world.cleared.load(Ordering::SeqCst), 1);
}

const EVENTS: &str = "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT, text TEXT,
  source TEXT NOT NULL DEFAULT 'storage', level TEXT NOT NULL DEFAULT 'info', payload TEXT, v INTEGER NOT NULL DEFAULT 1);";

#[test]
fn a_new_event_row_is_a_domain_item_and_the_old_ones_are_not() {
    let world = world("hub-events");
    world.sql(&format!(
        "{EVENTS} INSERT INTO events (time, kind, text) VALUES (1, 'disk.old', 'old');"
    ));
    let stream = world.open(&["disks"]);
    world.hub.poll(100);
    assert!(news(&stream).is_empty());
    world.sql("INSERT INTO events (time, kind, text) VALUES (2, 'disk.new', 'new');");
    world.hub.poll(101);
    let told = news(&stream);
    let [Item::Domain(row)] = told.as_slice() else {
        panic!("one domain item: {told:?}");
    };
    assert_eq!(
        (row.id, row.kind.as_str(), row.text.as_str()),
        (2, "disk.new", "new")
    );
    world.hub.poll(102);
    assert!(news(&stream).is_empty());
}

#[test]
fn the_setting_names_the_file_of_the_event_log() {
    let world = world("hub-history");
    std::fs::create_dir_all(world.dir.0.join("settings")).expect("dir");
    std::fs::write(world.dir.0.join("settings/historyStore"), "history\n").expect("setting");
    // the state database has events too, but the log is history.db now
    world.sql(&format!(
        "{EVENTS} INSERT INTO events (time, kind) VALUES (1, 'state.row');"
    ));
    let history = Connection::open(world.dir.0.join("history.db")).expect("open");
    history.execute_batch(EVENTS).expect("schema");
    let stream = world.open(&[]);
    world.hub.poll(100);
    history
        .execute_batch("INSERT INTO events (time, kind) VALUES (2, 'history.row');")
        .expect("row");
    world.hub.poll(101);
    let told = news(&stream);
    assert!(
        matches!(told.as_slice(), [Item::Domain(row)] if row.kind == "history.row"),
        "{told:?}"
    );
    // a refused setting reads nothing
    std::fs::write(world.dir.0.join("settings/historyStore"), "elsewhere\n").expect("setting");
    history
        .execute_batch("INSERT INTO events (time, kind) VALUES (3, 'later.row');")
        .expect("row");
    world.hub.poll(102);
    assert!(news(&stream).is_empty());
}

const HEARTBEAT: &str = "CREATE TABLE heartbeat (name TEXT PRIMARY KEY, time INTEGER NOT NULL, every INTEGER NOT NULL);";

#[test]
fn the_collector_going_down_and_coming_back_is_told_once_each() {
    let world = world("hub-beat");
    world.sql(&format!(
        "{HEARTBEAT} INSERT INTO heartbeat VALUES ('hs-live', 100, 5);"
    ));
    let stream = world.open(&[]);
    world.hub.poll(110);
    assert!(all(&stream).is_empty(), "fresh at the first look");
    world.hub.poll(116);
    assert_eq!(all(&stream), [Item::Down]);
    world.hub.poll(200);
    assert!(all(&stream).is_empty(), "down is told once");
    world.sql("UPDATE heartbeat SET time = 200;");
    world.hub.poll(201);
    assert_eq!(all(&stream), [Item::Up]);
}

#[test]
fn a_collector_that_is_down_at_the_first_look_is_told_down() {
    let world = world("hub-down");
    world.sql(&format!(
        "{HEARTBEAT} INSERT INTO heartbeat VALUES ('hs-live', 1, 5);"
    ));
    let stream = world.open(&[]);
    world.hub.poll(1000);
    assert_eq!(all(&stream), [Item::Down]);
}

#[test]
fn only_the_owner_changes_the_topics_of_a_stream_and_learns_the_new_generations() {
    let world = world("hub-subscribe");
    world.sql(&format!(
        "{TOPICS} INSERT INTO topics VALUES ('live:disks', 7, 1), ('shares', 3, 1), ('live:x', 1, 1);"
    ));
    world.hub.poll(100);
    let set = |names: &[&str]| {
        names
            .iter()
            .map(|n| (*n).to_owned())
            .collect::<BTreeSet<_>>()
    };
    let stream = world
        .hub
        .open(Some(set(&["x"])), "page-0001", "owner-a")
        .expect("open");
    assert_eq!(
        world
            .hub
            .subscribe("page-0001", "owner-b", &set(&["disks"])),
        None
    );
    assert_eq!(
        world.hub.subscribe("other-id", "owner-a", &set(&["disks"])),
        None
    );
    let done = world
        .hub
        .subscribe(
            "page-0001",
            "owner-a",
            &set(&["x", "disks", "shares", "none"]),
        )
        .expect("subscribed");
    assert_eq!(done.added, ["disks", "none", "shares"]);
    assert_eq!(done.generations.get("disks"), Some(&7));
    assert_eq!(done.generations.get("shares"), Some(&3));
    assert_eq!(done.generations.get("none"), None);
    world.hub.feed(&changed("disks", 8));
    assert_eq!(all(&stream), [changed("disks", 8)]);
    drop(stream);
    assert_eq!(
        world.hub.subscribe("page-0001", "owner-a", &set(&["x"])),
        None
    );
}

#[test]
fn the_leases_want_the_union_of_the_sets_or_every_topic() {
    let world = world("hub-demand");
    assert!(world.hub.demanded().is_empty());
    let _a = world.open(&["disks"]);
    let _b = world.open(&["shares", "disks"]);
    assert_eq!(
        world.hub.demanded(),
        BTreeSet::from(["disks".to_owned(), "shares".to_owned()])
    );
    let _everything = world.hub.open(None, "", "").expect("open");
    assert_eq!(world.hub.demanded(), BTreeSet::from(["*".to_owned()]));
}
