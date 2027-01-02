use super::*;
use crate::live::topics::parse;

const TABLE: &str = "status\tmonitor status\t5\n\
                     pools\tpool list\t30\tskip\tgateway\tdisks\tstatus\n";

fn stored(updated: i64, beat: Option<(i64, i64)>) -> Stored {
    Stored {
        documents: BTreeMap::from([(
            "status".to_string(),
            StoredDocument {
                out: "ok\n".to_string(),
                rc: Some(0),
                generation: 3,
                updated,
                ..StoredDocument::default()
            },
        )]),
        beat,
    }
}

fn with<T>(stored: &Stored, now: f64, ask: impl FnOnce(&View<'_>) -> T) -> T {
    let topics = parse(TABLE).expect("table");
    let core = topics.iter().map(|topic| topic.name.clone()).collect();
    let delays = BTreeMap::new();
    ask(&View {
        topics: &topics,
        core: &core,
        stored,
        delays: &delays,
        now,
    })
}

/// A method path does not fit the lifetime of the view.
fn status_lines(view: &View<'_>) -> String {
    view.status()
}

#[test]
fn a_running_collector_confirms_the_document_at_its_beat() {
    let out = with(&stored(100, Some((200, 5))), 202.5, status_lines);
    assert_eq!(
        out,
        "status\t5\t2\t3\t0\t-\t-\t-\tfresh\t2\t-\t-\t-\t-\n\
         pools\t30\t-1\t0\t-\t-\t-\tstatus\t-\t2\t-\t-\t-\t-\n"
    );
}

#[test]
fn without_a_beat_the_document_expires_and_check_says_the_collector_is_down() {
    let old = stored(100, None);
    assert!(
        with(&old, 200.0, status_lines).starts_with("status\t5\t100\t3\t0\t-\t-\t-\texpired\t-\t")
    );
    let lines = with(&old, 200.0, |view| check(view, &BTreeMap::new(), 10.0));
    assert!(lines.starts_with("live:down\t"), "{lines}");
    let none = Stored::default();
    assert_eq!(
        with(&none, 200.0, |view| check(view, &BTreeMap::new(), 10.0)),
        ""
    );
}

#[test]
fn check_gives_one_line_for_all_slow_topics_and_names_the_worst() {
    let topics = parse(TABLE).expect("table");
    let core = topics.iter().map(|topic| topic.name.clone()).collect();
    let stored = stored(200, Some((200, 5)));
    let slow = |collector: i64, browser: i64| Delays {
        collector_recent: vec![collector],
        browser_recent: vec![browser],
        ..Delays::default()
    };
    let delays = BTreeMap::from([
        ("status".to_string(), slow(15_000, 12_000)),
        ("pools".to_string(), slow(200, 58_000)),
        ("gone".to_string(), slow(99_000, 0)),
    ]);
    let lines = check(
        &View {
            topics: &topics,
            core: &core,
            stored: &stored,
            delays: &delays,
            now: 202.0,
        },
        &BTreeMap::new(),
        10.0,
    );
    assert_eq!(lines.lines().count(), 1, "{lines}");
    assert!(lines.starts_with("live:slow\t"), "{lines}");
    assert!(lines.contains("2 topic(s)"), "{lines}");
    assert!(
        lines.contains("'pools' with 58.0 s until a page showed it"),
        "{lines}"
    );
}

#[test]
fn raw_has_sorted_keys_and_knows_only_the_topics() {
    let one = stored(100, None);
    assert_eq!(with(&one, 200.0, |view| view.raw("nothing")), None);
    assert_eq!(
        with(&one, 200.0, |view| view.raw("status")).expect("raw"),
        "{\"bytes\": 3, \"err\": null, \"gen\": 3, \"out\": \"ok\\n\", \"rc\": 0, \"stored\": true, \"topic\": \"status\", \
         \"truncated\": false, \"ts\": 100, \"ts_err\": null}\n"
    );
}
