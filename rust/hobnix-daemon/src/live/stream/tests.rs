use super::*;
use std::collections::VecDeque;

/// A follower that gives what it is told, then ends.
#[derive(Debug)]
struct Script(VecDeque<Followed>);

impl LineFollower for Script {
    fn next_line(&mut self, _wait: Duration) -> Followed {
        self.0.pop_front().unwrap_or(Followed::Ended)
    }
}

#[derive(Default)]
struct Record {
    accepted: Vec<String>,
    flushes: usize,
    ups: usize,
}

impl Lines for Record {
    fn accept(&mut self, line: &str) -> bool {
        self.accepted.push(line.to_string());
        !line.contains("skip")
    }
    fn flush(&mut self) {
        self.flushes += 1;
    }
    fn up(&mut self) {
        self.ups += 1;
    }
}

fn run(script: Vec<Followed>, reconnected: bool) -> (Ended, Record) {
    let (_keep, stop) = watch::channel(false);
    let mut record = Record::default();
    let ended = follow(&mut Script(script.into()), &stop, &mut record, reconnected);
    (ended, record)
}

fn line(text: &str) -> Followed {
    Followed::Line(text.to_string())
}

#[test]
fn events_make_the_stream_up_and_one_burst_is_one_flush_at_the_end() {
    let (ended, record) = run(
        vec![
            line(r#"{"a":1}"#),
            line(r#"{"a":2}"#),
            line(r#"{"skip":1}"#),
        ],
        false,
    );
    assert_eq!(
        ended,
        Ended {
            up: true,
            reason: "the stream ended".to_string()
        }
    );
    assert_eq!(
        (record.accepted.len(), record.ups, record.flushes),
        (3, 1, 1)
    );
}

#[test]
fn a_line_that_is_no_event_is_the_error_text_and_a_stream_with_only_that_is_down() {
    let (ended, record) = run(
        vec![line("Error:   no\\tdocker\u{1b} here  "), line("")],
        false,
    );
    assert!(!ended.up);
    assert!(ended.reason.starts_with("Error:"), "{}", ended.reason);
    assert!(!ended.reason.contains('\u{1b}'));
    assert_eq!(
        (record.accepted.len(), record.ups, record.flushes),
        (0, 0, 0)
    );
}

#[test]
fn an_event_the_handler_refuses_is_not_a_burst() {
    let (ended, record) = run(vec![line(r#"{"skip":1}"#)], false);
    assert_eq!((ended.up, record.ups, record.flushes), (false, 0, 0));
}

#[test]
fn a_stop_ends_the_connection_and_flushes_what_came() {
    let (stop_now, stop) = watch::channel(false);
    let mut record = Record::default();
    let mut script = Script(vec![line(r#"{"a":1}"#)].into());
    stop_now.send(true).expect("stop");
    let ended = follow(&mut script, &stop, &mut record, false);
    assert!(!ended.up);
    assert_eq!(record.accepted.len(), 0);
}
