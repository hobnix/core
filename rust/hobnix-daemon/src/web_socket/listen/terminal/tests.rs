use super::*;
use std::io::Write;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

fn lines_of(written: &[u8]) -> Receiver<Event> {
    let (ours, theirs) = UnixStream::pair().expect("pair");
    let (sender, events) = channel();
    std::thread::spawn(move || read_inputs(theirs, &sender));
    // the reader runs already: a line longer than the socket buffer does not block the write
    let bytes = written.to_vec();
    std::thread::spawn(move || {
        let mut ours = ours;
        // the reader may end first on a line that is too long: the rest has nowhere to go
        ours.write_all(&bytes).unwrap_or_default();
    });
    events
}

fn next(events: &Receiver<Event>) -> Event {
    events
        .recv_timeout(Duration::from_secs(5))
        .expect("an event")
}

#[test]
fn the_lines_of_the_web_role_become_events_and_the_end_is_a_client_gone() {
    let events = lines_of(
        b"{\"event\":\"input\",\"data\":\"bHMK\"}\n{\"event\":\"resize\",\"columns\":100,\"rows\":30}\n",
    );
    assert!(matches!(
        next(&events),
        Event::Input(TerminalInput::Input { data }) if data == "bHMK"
    ));
    assert!(matches!(
        next(&events),
        Event::Input(TerminalInput::Resize {
            columns: 100,
            rows: 30
        })
    ));
    assert!(matches!(next(&events), Event::ClientGone));
}

#[test]
fn a_line_that_is_no_input_ends_the_terminal() {
    for bad in [
        &b"not json\n"[..],
        b"{\"event\":\"input\",\"data\":\"x\",\"more\":1}\n",
        b"{\"event\":\"close\"}\n",
        // a last line without its line end
        b"{\"event\":\"input\",\"data\":\"x\"}",
    ] {
        let events = lines_of(bad);
        assert!(matches!(next(&events), Event::ClientGone), "{bad:?}");
    }
}

#[test]
fn a_line_over_the_limit_ends_the_terminal() {
    let mut long = br#"{"event":"input","data":""#.to_vec();
    long.resize(usize::try_from(LINE_LIMIT).unwrap() + 10, b'a');
    long.extend_from_slice(b"\"}\n");
    let events = lines_of(&long);
    assert!(matches!(next(&events), Event::ClientGone));
}
