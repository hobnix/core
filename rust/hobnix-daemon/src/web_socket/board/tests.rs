//! The dashboard: the gates in the order of `_board`, the tiles as Python makes them (the expected JSON is what `_board` builds from the
//! same rows), and the private address rule.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::AuthSettings;
use crate::web_socket::page::now_seconds;
use crate::web_socket::reads::ReadSettings;
use hobnix_core::api::socket::Credential;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use hobnix_core::system::{Config, Host};

const TILES: &str = "Media\tJellyfin\thttp://j\tMovies\tfilm\tjellyfin\n-\tTdarr\thttp://t\t-\t-\ttdarr\nNet\tShort\thttp://s\nNet\tDup\thttp://d\tx\ty\tjellyfin\n";
const STATS: &str = "jellyfin\t0\tStreams\tok\t3\t-\njellyfin\t1\tDisk\tbad\t9\tGB\njellyfin\t2\tUsers\tok\t5\tusers\njellyfin\t3\tA\tok\t1\tu\njellyfin\t4\tB\tok\t2\tu\nnobody\t0\tX\tok\t1\t-\ntdarr\t0\tQueue\tok\t0\t-\n";

struct World {
    folder: PathBuf,
    signin: Signin,
    board: Board,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str, web: bool) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-board-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    if web {
        std::fs::write(folder.join("settings/dashboard"), "web").unwrap();
        std::fs::write(folder.join("capabilities"), "dashboard\n").unwrap();
    }
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    let now = now_seconds();
    let sessions = serde_json::json!({
        session_hash("anna-token"): {"user": "anna", "realm": "local", "role": "viewer", "created": now, "seen": now},
    });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            "HS_STATE_DIR" => file(""),
            "HS_CAPABILITIES_FILE" => file("capabilities"),
            _ => None,
        }
    };
    let page = PagePlaces::from_vars(vars, &folder);
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        page.clone(),
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts {
            sys_reads: vec![("services tiles", 0, TILES), ("services stats", 0, STATS)],
            ..FakeScripts::default()
        }),
    );
    let reads = ReadStore::new(host, ReadSettings::default(), page.clone()).expect("reads");
    let board = Board::new(
        reads,
        FeatureSettings::from_vars(vars),
        page,
        folder.join("incus-ui"),
    );
    World {
        folder,
        signin,
        board,
    }
}

fn visit(token: Option<&str>, client: &str) -> BoardRequest {
    BoardRequest {
        credential: token.map(|token| {
            serde_json::from_value::<Credential>(
                serde_json::json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
            )
            .expect("credential")
        }),
        client: client.to_owned(),
    }
}

fn said(world: &World, request: &BoardRequest) -> (u16, Value) {
    match world.board.answer(&world.signin, request) {
        ChangeOutcome::Answer { code, body } => (code, body),
        ChangeOutcome::Refused { .. } => panic!("refused"),
    }
}

#[test]
fn only_the_web_dashboard_with_its_capability_answers() {
    let off = world("off", false);
    assert_eq!(
        said(&off, &visit(Some("anna-token"), "192.168.1.5")),
        (404, json!({"error": "the dashboard is not the web one"}))
    );
    let setting_only = world("setting-only", true);
    std::fs::remove_file(setting_only.folder.join("capabilities")).unwrap();
    assert_eq!(
        said(&setting_only, &visit(Some("anna-token"), "192.168.1.5")).0,
        404
    );
}

#[test]
fn a_visitor_without_a_session_needs_the_open_setting_and_a_home_address() {
    let world = world("open", true);
    let none = visit(None, "192.168.1.5");
    assert_eq!(
        said(&world, &none),
        (
            403,
            json!({"error": "open dashboard is off: hs config set dashboardOpen true"})
        )
    );
    std::fs::write(world.folder.join("settings/dashboardOpen"), "True").unwrap();
    assert_eq!(
        said(&world, &none).0,
        200,
        "the setting is read without regard to case"
    );
    assert_eq!(
        said(&world, &visit(None, "8.8.8.8")),
        (
            403,
            json!({"error": "only from the home network or Tailscale"})
        )
    );
    // a cookie that is no session is no session
    assert_eq!(said(&world, &visit(Some("forged"), "8.8.8.8")).0, 403);
    assert_eq!(said(&world, &visit(Some("forged"), "100.100.1.1")).0, 200);
}

#[test]
fn a_session_always_works() {
    let world = world("session", true);
    assert_eq!(said(&world, &visit(Some("anna-token"), "8.8.8.8")).0, 200);
}

#[test]
fn a_locked_storage_has_no_tiles() {
    let world = world("locked", true);
    std::fs::write(world.folder.join("locked"), "").unwrap();
    assert_eq!(
        said(&world, &visit(Some("anna-token"), "192.168.1.5")),
        (
            200,
            json!({"schema": 1, "locked": true, "tiles": [], "incus_ui": false})
        )
    );
}

#[test]
fn the_tiles_carry_the_numbers_that_are_ok_as_the_python_board_builds_them() {
    let world = world("tiles", true);
    let (code, body) = said(&world, &visit(Some("anna-token"), "192.168.1.5"));
    assert_eq!(code, 200);
    assert_eq!(body["schema"], 1);
    assert_eq!(body["locked"], false);
    assert_eq!(
        body["tiles"],
        json!([
            {"description": "Movies", "group": "Media", "href": "http://j", "icon": "film", "service": "jellyfin", "stats": [], "title": "Jellyfin"},
            {"description": "", "group": "Other", "href": "http://t", "icon": "", "service": "tdarr", "stats": [{"label": "Queue", "unit": "", "value": "0"}], "title": "Tdarr"},
            {"description": "", "group": "Net", "href": "http://s", "icon": "", "service": "", "stats": [], "title": "Short"},
            {"description": "x", "group": "Net", "href": "http://d", "icon": "y", "service": "jellyfin",
             "stats": [{"label": "Streams", "unit": "", "value": "3"}, {"label": "Users", "unit": "users", "value": "5"}, {"label": "A", "unit": "u", "value": "1"}],
             "title": "Dup"}
        ])
    );
}

#[test]
fn the_incus_page_is_on_unless_the_file_says_another_word() {
    let world = world("incus", true);
    let on = |text: Option<&str>| {
        match text {
            Some(text) => std::fs::write(world.folder.join("incus-ui"), text).unwrap(),
            None => std::fs::remove_file(world.folder.join("incus-ui")).unwrap_or_default(),
        }
        said(&world, &visit(Some("anna-token"), "192.168.1.5")).1["incus_ui"].clone()
    };
    assert_eq!(on(None), json!(true), "no file: on");
    assert_eq!(on(Some("on\n")), json!(true));
    assert_eq!(on(Some("off\nmore")), json!(false));
    assert_eq!(on(Some("")), json!(false));
}

#[test]
fn the_open_dashboard_answers_the_home_network_and_not_the_rest() {
    for yes in [
        "10.0.0.1",
        "172.16.5.5",
        "192.168.1.5",
        "100.64.0.1",
        "127.0.0.1",
        "::1",
        "fc00::1",
        "fe80::1",
        "::ffff:192.168.1.5",
        "::FFFF:10.1.1.1",
        " 192.168.1.5 ",
        "fe80::1%eth0",
    ] {
        assert!(is_private_client(yes), "{yes}");
    }
    for no in [
        "8.8.8.8",
        "169.254.1.1",
        "172.32.0.1",
        "100.128.0.1",
        "2001:db8::1",
        "::ffff:8.8.8.8",
        "-",
        "",
        "x",
    ] {
        assert!(!is_private_client(no), "{no}");
    }
}
