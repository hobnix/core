//! The loop of the open terminal, with a fake shell on a real pty.

use super::super::*;
use super::*;

struct Running<'a> {
    lines: Receiver<TerminalLine>,
    sender: Sender<Event>,
    why: std::thread::ScopedJoinHandle<'a, &'static str>,
}

fn run_in<'a>(
    scope: &'a std::thread::Scope<'a, '_>,
    rig: &'a Rig,
    world: &'a World,
    live: Opened,
) -> Running<'a> {
    let (lines_in, lines) = channel();
    let sender = live.sender();
    let why = scope.spawn(move || {
        rig.relay.run(live, &world.signin, |line| {
            lines_in
                .send(line.clone())
                .map_err(|_gone| io::Error::from(io::ErrorKind::BrokenPipe))
        })
    });
    Running { lines, sender, why }
}

fn next(running: &Running<'_>) -> TerminalLine {
    running
        .lines
        .recv_timeout(Duration::from_secs(5))
        .expect("a line")
}

#[test]
fn what_the_shell_prints_comes_as_base64_and_what_is_typed_reaches_it() {
    let world = world("relay-io", true, false);
    let rig = rig("io", Some(programs()));
    let live = opened(&rig, &world, "host");
    std::thread::scope(|scope| {
        let running = run_in(scope, &rig, &world, live);
        let mut shell = slave(&rig);
        shell.write_all(b"hello\n").unwrap();
        let mut printed = Vec::new();
        while printed.len() < 7 {
            match next(&running) {
                TerminalLine::Output { data } => printed.extend(unb64(&data).unwrap()),
                other @ TerminalLine::End { .. } => panic!("{other:?}"),
            }
        }
        assert_eq!(printed, b"hello\r\n");
        let typed = TerminalInput::Input { data: b64(b"ls\n") };
        running.sender.send(Event::Input(typed)).unwrap();
        let mut got = [0_u8; 3];
        shell.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ls\n");
        running.sender.send(Event::ClientGone).unwrap();
        assert_eq!(running.why.join().unwrap(), "client left");
    });
    let log = events(&rig);
    assert_eq!(
        &log[log.len() - 2..],
        ["close", "stop_unit hs-web-term-07070707"].map(String::from),
        "{log:?}"
    );
    assert_eq!(rig.tickets.counts().1, 0, "the place came back");
}

#[test]
fn a_new_size_inside_the_bounds_reaches_the_terminal_and_the_shell() {
    let world = world("relay-size", true, false);
    let rig = rig("size", Some(programs()));
    let live = opened(&rig, &world, "host");
    std::thread::scope(|scope| {
        let running = run_in(scope, &rig, &world, live);
        let shell = slave(&rig);
        let size = |columns: i64, rows: i64| {
            running
                .sender
                .send(Event::Input(TerminalInput::Resize { columns, rows }))
                .unwrap();
        };
        size(132, 43);
        size(0, 10);
        size(501, 10);
        size(10, 201);
        size(-1, 5);
        let mut seen = (0, 0);
        for _ in 0..200 {
            let now = tcgetwinsize(&shell).unwrap();
            seen = (now.ws_col, now.ws_row);
            if seen == (132, 43) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(seen, (132, 43));
        running.sender.send(Event::ClientGone).unwrap();
        running.why.join().unwrap();
    });
    let winch = events(&rig)
        .iter()
        .filter(|event| *event == "signal WindowChange")
        .count();
    assert_eq!(winch, 1, "only the size inside the bounds was passed on");
}

#[test]
fn a_shell_that_ends_closes_the_terminal_with_1000() {
    let world = world("relay-ended", true, false);
    let rig = rig("ended", Some(programs()));
    let live = opened(&rig, &world, "host");
    std::thread::scope(|scope| {
        let running = run_in(scope, &rig, &world, live);
        running.sender.send(Event::ShellEnded).unwrap();
        assert_eq!(
            next(&running),
            TerminalLine::End {
                code: 1000,
                reason: "shell ended".to_owned()
            }
        );
        assert_eq!(running.why.join().unwrap(), "shell ended");
    });
    assert!(events(&rig).contains(&"close".to_owned()));
}

#[test]
fn a_page_that_cannot_be_written_to_ends_the_terminal() {
    let world = world("relay-gone", true, false);
    let rig = rig("gone", Some(programs()));
    let live = opened(&rig, &world, "host");
    let sender = live.sender();
    sender.send(Event::Output(b"x".to_vec())).unwrap();
    let why = rig.relay.run(live, &world.signin, |_line| {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    });
    assert_eq!(why, "client left");
    assert_eq!(rig.tickets.counts().1, 0);
}

#[test]
fn an_idle_terminal_closes_with_4001() {
    let world = world("relay-idle", true, false);
    std::fs::write(
        world.folder.join("settings/webTerminalIdleMinutes"),
        "0.0005",
    )
    .unwrap();
    let rig = rig("idle", Some(programs()));
    let live = opened(&rig, &world, "host");
    assert_eq!(rig.relay.run(live, &world.signin, |_line| Ok(())), "idle");
}

#[test]
fn an_old_terminal_closes_with_4002() {
    let world = world("relay-old", true, false);
    std::fs::write(world.folder.join("settings/webTerminalMaxHours"), "0.00001").unwrap();
    let rig = rig("old", Some(programs()));
    let live = opened(&rig, &world, "host");
    let (lines_in, lines) = channel();
    let why = rig.relay.run(live, &world.signin, |line| {
        lines_in
            .send(line.clone())
            .map_err(|_gone| io::Error::from(io::ErrorKind::BrokenPipe))
    });
    assert_eq!(why, "time limit");
    let last = lines.try_iter().last().expect("a line");
    assert_eq!(
        last,
        TerminalLine::End {
            code: 4002,
            reason: "time limit".to_owned()
        }
    );
}

#[test]
fn a_lock_that_comes_while_an_instance_terminal_is_open_ends_it_with_4003() {
    let world = world("relay-lock", true, false);
    let rig = rig("lock", Some(programs()));
    let live = opened(&rig, &world, "web-ct");
    std::fs::write(world.folder.join("locked"), "").unwrap();
    let (lines_in, lines) = channel();
    let why = rig.relay.run(live, &world.signin, |line| {
        lines_in
            .send(line.clone())
            .map_err(|_gone| io::Error::from(io::ErrorKind::BrokenPipe))
    });
    assert_eq!(why, "session ended");
    let last = lines.try_iter().last().expect("a line");
    assert_eq!(
        last,
        TerminalLine::End {
            code: 4003,
            reason: "session ended".to_owned()
        }
    );
}

#[test]
fn a_ticket_request_is_not_an_open_request() {
    // the two operations take different fields: a ticket request cannot be replayed as an open request
    let ticket = serde_json::to_value(TicketRequest {
        credential: open_request("anna-token", "x").credential,
        client: "c".to_owned(),
        target: "host".to_owned(),
    })
    .unwrap();
    assert!(serde_json::from_value::<TerminalOpenRequest>(ticket).is_err());
}
