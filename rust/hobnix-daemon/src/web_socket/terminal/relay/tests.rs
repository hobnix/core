//! The open terminal: every gate of `_terminal_ws` by name, and the loop with a fake shell on a real pty.

use super::super::tests::{NOW, World, world};
use super::*;
use hobnix_core::api::socket::TicketRequest;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeShells, FakeSystemd};
use hobnix_core::system::{Config, Host};
use hobnix_core::terminal::Programs;
use rustix::termios::tcgetwinsize;
use serde_json::json;
use std::fs::File;
use std::os::fd::OwnedFd;

pub(super) const FAST: Timing = Timing {
    tick: Duration::from_millis(10),
    check: Duration::from_millis(10),
    close_wait: Duration::from_millis(50),
};

pub(super) struct Rig {
    pub(super) relay: Relay,
    pub(super) tickets: Arc<Tickets>,
    pub(super) shells: FakeShells,
    passwd: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        std::fs::remove_file(&self.passwd).unwrap_or_default();
    }
}

pub(super) fn programs() -> Programs {
    Programs {
        systemd_run: "/x/sr".to_owned(),
        tmux: Some("/x/tmux".to_owned()),
        incus: "/x/incus".to_owned(),
    }
}

pub(super) fn rig(name: &str, programs: Option<Programs>) -> Rig {
    let passwd = std::env::temp_dir().join(format!("hobnixd-passwd-{name}-{}", std::process::id()));
    std::fs::write(
        &passwd,
        "root:x:0:0:root:/root:/bin/sh\nadminuser:x:1000:100:Admin:/home/adminuser:/bin/bash\n",
    )
    .unwrap();
    let shells = FakeShells {
        programs,
        ..FakeShells::default()
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_shells(Box::new(shells.clone()));
    let tickets = Arc::new(Tickets::new(
        Host::from_config(&Config::from_env()),
        Limits::TERMINAL,
    ));
    let relay = Relay::new(
        Arc::clone(&tickets),
        host,
        passwd.clone(),
        Journal::new(Level::Error),
        FAST,
    );
    Rig {
        relay,
        tickets,
        shells,
        passwd,
    }
}

use super::super::Limits;

pub(super) fn open_request(token: &str, ticket: &str) -> TerminalOpenRequest {
    TerminalOpenRequest {
        credential: serde_json::from_value(
            json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
        )
        .expect("credential"),
        client: "192.168.1.5".to_owned(),
        ticket: ticket.to_owned(),
    }
}

pub(super) fn ticket_for(rig: &Rig, token: &str, target: &str) -> String {
    rig.tickets
        .issue(&session_hash(token), target, NOW)
        .expect("ticket")
}

pub(super) fn opened(rig: &Rig, world: &World, target: &str) -> Opened {
    let ticket = ticket_for(rig, "anna-token", target);
    rig.relay
        .open(&world.signin, &open_request("anna-token", &ticket), NOW)
        .expect("open")
}

pub(super) fn events(rig: &Rig) -> Vec<String> {
    rig.shells.events.lock().unwrap().clone()
}

/// The slave end of the terminal of the first shell, as a file the test can write to and read from.
pub(super) fn slave(rig: &Rig) -> File {
    let terminals = rig.shells.terminals.lock().unwrap();
    let fd: &OwnedFd = terminals.first().expect("a terminal");
    File::from(fd.try_clone().unwrap())
}

#[test]
fn the_switch_is_checked_first() {
    let off = world("relay-off", false, false);
    let rig = rig("off", Some(programs()));
    let ticket = ticket_for(&rig, "anna-token", "host");
    let outcome = rig
        .relay
        .open(&off.signin, &open_request("anna-token", &ticket), NOW);
    assert_eq!(outcome.unwrap_err(), TerminalOpened::Off);
}

#[test]
fn no_session_and_no_good_ticket_are_a_403_ticket() {
    let world = world("relay-ticket", true, false);
    let rig = rig("ticket", Some(programs()));
    let refused =
        |request: &TerminalOpenRequest| rig.relay.open(&world.signin, request, NOW).unwrap_err();
    let ticket = ticket_for(&rig, "anna-token", "host");
    assert_eq!(
        refused(&open_request("nobody", &ticket)),
        TerminalOpened::Ticket,
        "no session"
    );
    // the ticket was not redeemed by the request without a session, so it still works for its own session
    let other = ticket_for(&rig, "other-token", "host");
    assert_eq!(
        refused(&open_request("anna-token", &other)),
        TerminalOpened::Ticket,
        "a ticket of another session"
    );
    assert_eq!(
        refused(&open_request("anna-token", "forged")),
        TerminalOpened::Ticket
    );
    let old = ticket_for(&rig, "anna-token", "host");
    let late = NOW + 31;
    assert_eq!(
        rig.relay
            .open(&world.signin, &open_request("anna-token", &old), late)
            .unwrap_err(),
        TerminalOpened::Ticket,
        "30 seconds are over"
    );
    // a failed try uses a ticket up, right or wrong; the first one never got to be redeemed (no session) and still waits
    assert_eq!(rig.tickets.counts().0, 1);
    let first = open_request("anna-token", &ticket);
    assert!(rig.relay.open(&world.signin, &first, NOW).is_ok());
}

#[test]
fn a_ticket_opens_one_terminal_once() {
    let world = world("relay-once", true, false);
    let rig = rig("once", Some(programs()));
    let ticket = ticket_for(&rig, "anna-token", "host");
    let request = open_request("anna-token", &ticket);
    let first = rig.relay.open(&world.signin, &request, NOW).expect("open");
    assert_eq!(
        rig.relay.open(&world.signin, &request, NOW).unwrap_err(),
        TerminalOpened::Ticket,
        "a ticket is gone after its first use"
    );
    drop(first);
}

#[test]
fn an_instance_needs_an_unlocked_storage_and_the_host_does_not() {
    let world = world("relay-locked", true, true);
    let rig = rig("locked", Some(programs()));
    let ticket = ticket_for(&rig, "anna-token", "web-ct");
    assert_eq!(
        rig.relay
            .open(&world.signin, &open_request("anna-token", &ticket), NOW)
            .unwrap_err(),
        TerminalOpened::Locked
    );
    let host = ticket_for(&rig, "anna-token", "host");
    assert!(
        rig.relay
            .open(&world.signin, &open_request("anna-token", &host), NOW)
            .is_ok()
    );
}

#[test]
fn a_third_terminal_of_a_session_is_a_429() {
    let world = world("relay-many", true, false);
    let rig = rig("many", Some(programs()));
    let first = opened(&rig, &world, "host");
    let second = opened(&rig, &world, "host");
    let ticket = ticket_for(&rig, "anna-token", "host");
    assert_eq!(
        rig.relay
            .open(&world.signin, &open_request("anna-token", &ticket), NOW)
            .unwrap_err(),
        TerminalOpened::TooMany
    );
    drop((first, second));
    assert_eq!(rig.tickets.counts().1, 0, "the places came back");
}

#[test]
fn a_shell_that_cannot_be_started_is_a_500_and_gives_the_place_back() {
    let world = world("relay-failed", true, false);
    let rig = rig("failed", None);
    let ticket = ticket_for(&rig, "anna-token", "host");
    assert_eq!(
        rig.relay
            .open(&world.signin, &open_request("anna-token", &ticket), NOW)
            .unwrap_err(),
        TerminalOpened::Failed
    );
    assert_eq!(rig.tickets.counts().1, 0);
}

#[test]
fn the_shell_runs_as_the_local_account_in_a_tmux_session_of_the_web_user() {
    let world = world("relay-argv", true, false);
    let rig = rig("argv", Some(programs()));
    let _live = opened(&rig, &world, "host");
    let log = events(&rig);
    assert!(
        log[0].starts_with("run /x/sr --quiet --collect --unit hs-web-tmux -p User=adminuser"),
        "{log:?}"
    );
    let start = &log[1];
    assert!(
        start.starts_with(
            "start /x/sr --quiet --pty --collect --wait --send-sighup --unit hs-web-term-"
        ),
        "{start}"
    );
    assert!(
        start.contains("-p User=adminuser -p WorkingDirectory=/home/adminuser"),
        "{start}"
    );
    assert!(start.contains("new-session -A -s w-anna-host"), "{start}");
}

mod run;
