//! The tickets of the browser terminal: every gate of `_terminal_ticket` by name, and the book itself.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::PagePlaces;
use hobnix_core::api::socket::AuthOutcome;
use hobnix_core::auth::csrf_for;
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use serde_json::json;
use std::path::PathBuf;

pub(super) const NOW: u64 = 1_000_000;

pub(super) struct World {
    pub(super) folder: PathBuf,
    pub(super) signin: Signin,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

/// A server with two sessions: `anna-token` an admin, `vera-token` a viewer; the terminal on or off, the storage locked or not.
pub(super) fn world(name: &str, terminal: bool, locked: bool) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-term-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(
        folder.join("sys-roles.tsv"),
        "# words\trole\nnetmap counters\tapp-manager\n",
    )
    .unwrap();
    if locked {
        std::fs::write(folder.join("locked"), "").unwrap();
    }
    let now = crate::web_socket::page::now_seconds();
    let session = |user: &str, role: &str| json!({"user": user, "realm": "local", "role": role, "created": now, "seen": now});
    let sessions = json!({
        session_hash("anna-token"): session("anna", "admin"),
        session_hash("vera-token"): session("vera", "viewer"),
        session_hash("other-token"): session("anna", "admin"),
    });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            "HS_WEB_TERMINAL" => terminal.then(|| "1".to_owned()),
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
    World { folder, signin }
}

fn tickets(limits: Limits) -> Tickets {
    // the real random source: every ticket differs
    Tickets::new(Host::from_config(&Config::from_env()), limits)
}

fn ask(token: &str, csrf: &str, target: &str) -> TicketRequest {
    TicketRequest {
        credential: serde_json::from_value(json!({"kind": "cookie", "token": token, "csrf": csrf}))
            .expect("credential"),
        client: "192.168.1.5".to_owned(),
        target: target.to_owned(),
    }
}

fn good(token: &str, target: &str) -> TicketRequest {
    ask(token, &csrf_for(token), target)
}

fn status(outcome: &TicketOutcome) -> Option<u16> {
    match outcome {
        TicketOutcome::Refused {
            refusal: AuthOutcome::Refused { status, .. },
        } => Some(*status),
        TicketOutcome::Issued { .. }
        | TicketOutcome::Refused { .. }
        | TicketOutcome::Off
        | TicketOutcome::BadTarget
        | TicketOutcome::Locked
        | TicketOutcome::TooMany => None,
    }
}

fn issued(outcome: TicketOutcome) -> String {
    match outcome {
        TicketOutcome::Issued { ticket } => ticket,
        other @ (TicketOutcome::Refused { .. }
        | TicketOutcome::Off
        | TicketOutcome::BadTarget
        | TicketOutcome::Locked
        | TicketOutcome::TooMany) => panic!("no ticket: {other:?}"),
    }
}

#[test]
fn no_session_is_a_401_and_a_bad_csrf_token_a_403() {
    let world = world("auth", true, false);
    let book = tickets(Limits::TERMINAL);
    let nobody = terminal_ticket(&book, &world.signin, &good("nobody", "host"), NOW);
    assert_eq!(status(&nobody), Some(401));
    let forged = terminal_ticket(
        &book,
        &world.signin,
        &ask("anna-token", "forged", "host"),
        NOW,
    );
    assert_eq!(status(&forged), Some(403));
    assert_eq!(book.counts(), (0, 0), "nothing was issued");
}

#[test]
fn only_an_admin_gets_a_shell() {
    let world = world("role", true, false);
    let book = tickets(Limits::TERMINAL);
    let viewer = terminal_ticket(&book, &world.signin, &good("vera-token", "host"), NOW);
    assert_eq!(status(&viewer), Some(403));
    assert_eq!(book.counts(), (0, 0));
}

#[test]
fn a_bearer_token_gets_nothing() {
    let world = world("bearer", true, false);
    let book = tickets(Limits::TERMINAL);
    let request = TicketRequest {
        credential: serde_json::from_value(
            json!({"kind": "bearer", "header": "Bearer hs_nothing"}),
        )
        .expect("credential"),
        client: "192.168.1.5".to_owned(),
        target: "host".to_owned(),
    };
    let outcome = terminal_ticket(&book, &world.signin, &request, NOW);
    assert!(status(&outcome).is_some(), "{outcome:?}");
    assert_eq!(book.counts(), (0, 0));
}

#[test]
fn the_switch_the_target_and_the_lock_are_checked_in_that_order() {
    let off = world("off", false, false);
    let book = tickets(Limits::TERMINAL);
    assert_eq!(
        terminal_ticket(&book, &off.signin, &good("anna-token", "host"), NOW),
        TicketOutcome::Off
    );
    let on = world("on", true, false);
    for target in ["", "Host", "1a", "a b", "a/b", &"a".repeat(42)] {
        assert_eq!(
            terminal_ticket(&book, &on.signin, &good("anna-token", target), NOW),
            TicketOutcome::BadTarget,
            "{target:?}"
        );
    }
    let locked = world("locked", true, true);
    assert_eq!(
        terminal_ticket(&book, &locked.signin, &good("anna-token", "web-ct"), NOW),
        TicketOutcome::Locked
    );
    issued(terminal_ticket(
        &book,
        &locked.signin,
        &good("anna-token", "host"),
        NOW,
    ));
}

#[test]
fn the_33rd_waiting_ticket_is_refused_and_a_used_or_old_one_makes_room() {
    let world = world("many", true, false);
    let book = tickets(Limits::TERMINAL);
    let mut first = String::new();
    for count in 0..MAX_PENDING {
        let ticket = issued(terminal_ticket(
            &book,
            &world.signin,
            &good("anna-token", "host"),
            NOW,
        ));
        if count == 0 {
            first = ticket;
        }
    }
    assert_eq!(
        terminal_ticket(&book, &world.signin, &good("anna-token", "host"), NOW),
        TicketOutcome::TooMany
    );
    assert!(
        book.redeem(&first, &session_hash("anna-token"), NOW)
            .is_some()
    );
    issued(terminal_ticket(
        &book,
        &world.signin,
        &good("anna-token", "host"),
        NOW,
    ));
    // thirty seconds later every waiting ticket is over and gone
    issued(terminal_ticket(
        &book,
        &world.signin,
        &good("anna-token", "host"),
        NOW + TICKET_TTL + 1,
    ));
    assert_eq!(book.counts().0, 1);
}

#[test]
fn a_ticket_is_used_once_for_its_own_session_and_before_30_seconds_are_over() {
    let book = tickets(Limits::TERMINAL);
    let session = session_hash("anna-token");
    let ticket = book.issue(&session, "web-ct", NOW).expect("ticket");
    assert_eq!(ticket.len(), 48, "24 random bytes as hex");
    assert_eq!(
        book.redeem(&ticket, &session, NOW + TICKET_TTL).as_deref(),
        Some("web-ct")
    );
    assert_eq!(book.redeem(&ticket, &session, NOW), None, "used once");

    let over = book.issue(&session, "host", NOW).expect("ticket");
    assert_eq!(
        book.redeem(&over, &session, NOW + TICKET_TTL + 1),
        None,
        "30 s are over"
    );

    let stolen = book.issue(&session, "host", NOW).expect("ticket");
    let other = session_hash("other-token");
    assert_eq!(book.redeem(&stolen, &other, NOW), None, "another session");
    assert_eq!(
        book.redeem(&stolen, &session, NOW),
        None,
        "gone after the failed try, right or wrong"
    );

    let unknown = book.issue(&session, "host", NOW).expect("ticket");
    assert_eq!(book.redeem("not-a-ticket", &session, NOW), None);
    assert_eq!(book.redeem(&unknown, "", NOW), None, "no session");
    assert_eq!(book.counts().0, 0);
}

#[test]
fn a_ticket_is_for_its_own_target() {
    let book = tickets(Limits::TERMINAL);
    let session = session_hash("anna-token");
    let ticket = book.issue(&session, "web-ct", NOW).expect("ticket");
    // the target is the ticket's, not the WebSocket's: the page cannot ask for another one
    assert_eq!(
        book.redeem(&ticket, &session, NOW).as_deref(),
        Some("web-ct")
    );
}

#[test]
fn open_terminals_are_counted_per_session_and_in_all() {
    let book = tickets(Limits::TERMINAL);
    let anna = session_hash("anna-token");
    let vera = session_hash("vera-token");
    let first = book.acquire(&anna).expect("one");
    let second = book.acquire(&anna).expect("two");
    assert!(
        book.acquire(&anna).is_none(),
        "{MAX_PER_SESSION} per session"
    );
    let third = book.acquire(&vera).expect("another session");
    let fourth = book.acquire(&vera).expect("another session");
    assert!(
        book.acquire(&session_hash("other-token")).is_none(),
        "{MAX_TOTAL} in all"
    );
    drop(first);
    assert_eq!(book.counts().1, 3);
    let again = book.acquire(&anna).expect("the place came back");
    assert_eq!(book.counts().1, 4);
    drop((second, third, fourth));
    assert_eq!(book.counts().1, 1, "only the place taken again is left");
    drop(again);
    assert_eq!(book.counts().1, 0);
}

#[test]
fn a_target_is_host_or_an_instance_name() {
    assert!(valid_target("host"));
    assert!(valid_target("web-ct-2"));
    assert!(valid_target(&format!("a{}", "b".repeat(40))));
    assert!(!valid_target(&format!("a{}", "b".repeat(41))));
    assert!(!valid_target(""));
    assert!(!valid_target("-a"));
    assert!(!valid_target("a_b"));
    assert!(!valid_target("é"));
}
