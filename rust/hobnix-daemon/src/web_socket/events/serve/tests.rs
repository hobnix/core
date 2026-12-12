//! The stream and the subscribe line with a real hub, a session and a temporary state database.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::events::{EventHub, HubSettings};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use rusqlite::Connection;
use std::cell::RefCell;
use std::path::PathBuf;

struct World {
    folder: PathBuf,
    signin: Signin,
    hub: Arc<EventHub>,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-stream-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    let now = now_seconds();
    let session = |user: &str| json!({"user": user, "realm": "local", "role": "viewer", "created": now, "seen": now});
    let sessions = json!({
        session_hash("vera-token"): session("vera"),
        session_hash("ben-token"): session("ben"),
    });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            _ => None,
        }
    };
    let page = PagePlaces::from_vars(vars, &folder);
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        page,
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    let hub = EventHub::new(
        HubSettings {
            state_db: folder.join("state.db"),
            settings_dir: folder.join("settings"),
        },
        Box::new(|| {}),
    );
    World {
        folder,
        signin,
        hub,
    }
}

fn sql(world: &World, sql: &str) {
    Connection::open(world.folder.join("state.db"))
        .expect("open")
        .execute_batch(sql)
        .expect("sql");
}

fn credential(token: &str) -> Credential {
    serde_json::from_value(json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}))
        .expect("credential")
}

fn request(token: &str, topics: Option<&str>, sid: &str, last: &str) -> EventsRequest {
    EventsRequest {
        credential: credential(token),
        client: "192.168.1.5".to_owned(),
        topics: topics.map(str::to_owned),
        sid: sid.to_owned(),
        last_event_id: last.to_owned(),
    }
}

#[test]
fn topics_are_a_comma_list_or_a_list_of_names() {
    let set = |names: &[&str]| -> Option<BTreeSet<String>> {
        Some(names.iter().map(|n| (*n).to_owned()).collect())
    };
    assert_eq!(parse_topics(&json!("a,b,,c")), set(&["a", "b", "c"]));
    assert_eq!(parse_topics(&json!("")), set(&[]));
    assert_eq!(
        parse_topics(&json!(["a", "*", "x:y@z=1"])),
        set(&["*", "a", "x:y@z=1"])
    );
    for bad in [
        json!(5),
        json!(null),
        json!([1]),
        json!("a b"),
        json!("-a"),
        json!(["_a"]),
        json!({"a": 1}),
    ] {
        assert_eq!(parse_topics(&bad), None, "{bad}");
    }
    let many: Vec<String> = (0..257).map(|n| format!("t{n}")).collect();
    assert_eq!(parse_topics(&json!(many)), None);
    assert_eq!(parse_topics(&json!("a".repeat(129))), None);
}

#[test]
fn a_stream_needs_a_session_and_room_and_topics() {
    let world = world("open");
    let open = |token: &str, topics: Option<&str>| {
        world
            .hub
            .open_for(&world.signin, &request(token, topics, "", ""))
    };
    assert!(matches!(
        open("nobody", None),
        Err(EventsOpened::Refused {
            refusal: AuthOutcome::Refused { status: 401, .. }
        })
    ));
    assert!(matches!(
        open("vera-token", Some("a b")),
        Err(EventsOpened::BadTopics)
    ));
    let bearer = EventsRequest {
        credential: serde_json::from_value(json!({"kind": "bearer", "header": "Bearer hn_x"}))
            .expect("bearer"),
        ..request("vera-token", None, "", "")
    };
    assert!(matches!(
        world.hub.open_for(&world.signin, &bearer),
        Err(EventsOpened::Refused {
            refusal: AuthOutcome::Refused { status: 403, .. }
        })
    ));
    let held: Vec<Opened> = (0..32)
        .map(|_| open("vera-token", None).expect("room"))
        .collect();
    assert!(matches!(open("vera-token", None), Err(EventsOpened::Full)));
    drop(held);
    assert!(open("vera-token", None).is_ok());
}

#[test]
fn a_stream_that_comes_back_is_told_down_and_gets_the_rows_it_missed() {
    let world = world("replay");
    sql(
        &world,
        "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT, text TEXT,
           source TEXT NOT NULL DEFAULT 'storage', level TEXT NOT NULL DEFAULT 'info', payload TEXT, v INTEGER NOT NULL DEFAULT 1);
         INSERT INTO events (id, time, kind) VALUES (1, 1, 'a'), (2, 2, 'b'), (3, 3, 'c');",
    );
    world.hub.poll(10_000);
    let opened = world
        .hub
        .open_for(&world.signin, &request("vera-token", None, "", "1"))
        .expect("open");
    assert_eq!(opened.sent, 3);
    let kinds: Vec<String> = opened
        .first
        .iter()
        .map(|line| match line {
            StreamLine::Domain { row } => row["kind"].as_str().unwrap_or_default().to_owned(),
            StreamLine::Down => "Down".to_owned(),
            StreamLine::Changed { .. } | StreamLine::Resync | StreamLine::Up | StreamLine::Beat => {
                String::new()
            }
        })
        .collect();
    assert_eq!(kinds, ["Down", "b", "c"]);
    // an id the log never had, or one that is not a number, is a resync or nothing
    let behind = world
        .hub
        .open_for(&world.signin, &request("vera-token", None, "", "99"))
        .expect("open");
    assert!(behind.first.contains(&StreamLine::Resync));
    let plain = world
        .hub
        .open_for(&world.signin, &request("vera-token", None, "", "x1"))
        .expect("open");
    assert!(
        !plain
            .first
            .iter()
            .any(|line| matches!(line, StreamLine::Domain { .. }))
    );
}

#[test]
fn an_item_is_a_line_and_silence_is_a_beat_and_a_failed_write_ends_the_stream() {
    let world = world("run");
    let asked = request("vera-token", Some("disks"), "", "");
    let opened = world.hub.open_for(&world.signin, &asked).expect("open");
    world.hub.feed(&Item::Changed {
        topic: "disks".to_owned(),
        generation: 4,
    });
    world.hub.feed(&Item::Changed {
        topic: "shares".to_owned(),
        generation: 9,
    });
    world.hub.feed(&Item::Up);
    let written = RefCell::new(Vec::new());
    run(
        opened,
        &world.signin,
        &asked,
        Duration::from_millis(5),
        |line| {
            let mut lines = written.borrow_mut();
            lines.push(line.clone());
            if lines.len() >= 4 {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            Ok(())
        },
    );
    assert_eq!(
        written.into_inner(),
        [
            StreamLine::Changed {
                topic: "disks".to_owned(),
                generation: 4
            },
            StreamLine::Up,
            StreamLine::Beat,
            StreamLine::Beat,
        ]
    );
    assert_eq!(world.hub.open_count(), 0, "the stream is closed");
}

#[test]
fn only_the_owner_changes_the_topics_of_a_stream() {
    let world = world("subscribe");
    sql(
        &world,
        "CREATE TABLE topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL, time INTEGER);
         INSERT INTO topics VALUES ('live:disks', 7, 1);",
    );
    world.hub.poll(100);
    let _open = world
        .hub
        .open_for(
            &world.signin,
            &request("vera-token", Some("x"), "page-0001", ""),
        )
        .expect("open");
    let call = |token: &str, sid: Value, topics: Value| {
        let asked = EventsSubscribeRequest {
            credential: credential(token),
            client: "192.168.1.5".to_owned(),
            sid,
            topics,
        };
        match subscribe(&world.hub, &world.signin, &asked) {
            ChangeOutcome::Answer { code, body } => (code, body),
            ChangeOutcome::Refused {
                refusal: AuthOutcome::Refused { status, .. },
            } => (status, Value::Null),
            ChangeOutcome::Refused { .. } => (0, Value::Null),
        }
    };
    assert_eq!(
        call("vera-token", json!("page-0001"), json!(["x", "disks"])),
        (200, json!({"ok": true, "count": 2, "gens": {"disks": 7}}))
    );
    assert_eq!(call("ben-token", json!("page-0001"), json!(["x"])).0, 404);
    assert_eq!(call("vera-token", json!("page-9999"), json!(["x"])).0, 404);
    let wrong = json!({"error": "Need sid (the stream id) and topics (a list of topic names)."});
    for (sid, topics) in [
        (json!(5), json!(["x"])),
        (json!("short"), json!(["x"])),
        (json!("page-0001"), json!(5)),
        (json!("page-0001"), json!(["a b"])),
    ] {
        assert_eq!(call("vera-token", sid, topics), (400, wrong.clone()));
    }
    assert_eq!(call("nobody", json!("page-0001"), json!(["x"])).0, 401);
}
