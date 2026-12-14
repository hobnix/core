use super::*;

fn line(action: &str, source: &str, project: Option<&str>) -> String {
    let project = project.map_or(String::new(), |project_name| {
        format!(r#","project":"{project_name}""#)
    });
    format!(
        r#"{{"type":"lifecycle","timestamp":"2026-12-13T00:00:00Z","metadata":{{"action":"{action}","source":"{source}","context":{{"secret":"x"}}}}{project}}}"#
    )
}

#[test]
fn an_instance_event_names_the_action_the_instance_and_the_project() {
    let found = parse_lifecycle(&line(
        "instance-started",
        "/1.0/instances/web?project=p",
        Some("p"),
    ));
    assert_eq!(
        found,
        Some(Lifecycle {
            action: "started".into(),
            instance: "web".into(),
            project: "p".into()
        })
    );
    let default = parse_lifecycle(&line("instance-renamed", "/1.0/instances/a.b_c-1", None));
    assert_eq!(
        default.map(|event| event.project),
        Some("default".to_string())
    );
}

#[test]
fn what_is_no_change_of_an_instance_is_none() {
    for text in [
        line("image-created", "/1.0/images/abc", None),
        line("instance-exec", "/1.0/instances/web", None),
        line(
            "instance-snapshot-created",
            "/1.0/instances/web/snapshots/s",
            None,
        ),
        line("instance-started", "/1.0/networks/br0", None),
        line("instance-started", "/1.0/instances/-bad", None),
        line(
            "instance-started",
            &format!("/1.0/instances/{}", "a".repeat(64)),
            None,
        ),
        line("instance-started", "/1.0/instances/web", Some("bad name")),
        r#"{"type":"logging","metadata":{}}"#.to_string(),
        "not json".to_string(),
        "[]".to_string(),
        r#"{"type":"lifecycle","metadata":{"action":5,"source":"x"}}"#.to_string(),
    ] {
        assert_eq!(parse_lifecycle(&text), None, "{text}");
    }
    // a project that is not a text is no project
    let odd = r#"{"type":"lifecycle","project":5,"metadata":{"action":"instance-started","source":"/1.0/instances/web"}}"#;
    assert_eq!(parse_lifecycle(odd), None);
    let null = r#"{"type":"lifecycle","project":null,"metadata":{"action":"instance-started","source":"/1.0/instances/web"}}"#;
    assert!(parse_lifecycle(null).is_some());
}

#[test]
fn four_actions_become_events_of_the_log() {
    assert_eq!(event_kind("created"), Some("ct.created"));
    assert_eq!(event_kind("shutdown"), Some("ct.stopped"));
    assert_eq!(event_kind("renamed"), None);
    assert_eq!(event_text("ct.started", "web"), "web started");
    assert_eq!(event_text("ct.deleted", "web"), "web was deleted");
}

#[test]
fn the_same_event_again_is_one_event_and_a_window_holds_back_a_flood() {
    let mut limiter = Limiter::new(Limits {
        same: 10.0,
        per_window: 2,
        window: 60.0,
    });
    assert!(limiter.admit("ct.started", "a", 0.0).write);
    assert!(!limiter.admit("ct.started", "a", 5.0).write);
    assert!(limiter.admit("ct.started", "a", 11.0).write);
    // the window is full: a third and fourth are held back and counted
    assert!(!limiter.admit("ct.created", "b", 12.0).write);
    assert!(!limiter.admit("ct.created", "c", 13.0).write);
    // the next window says how many were left out, once
    let later = limiter.admit("ct.created", "d", 61.0);
    assert_eq!((later.write, later.skipped_before), (true, 2));
    assert_eq!(limiter.admit("ct.created", "e", 62.0).skipped_before, 0);
}

#[test]
fn a_burst_ends_after_its_quiet_time_or_its_longest_wait() {
    let mut burst = Burst::default();
    assert!(!burst.is_open() && burst.due().is_none() && !burst.ended(100.0));
    burst.note(10.0);
    burst.note(10.5);
    assert_eq!(burst.due(), Some(11.5));
    assert!(!burst.ended(11.0) && burst.ended(11.5));
    // events that never stop end the burst at the longest wait after the first
    let mut busy = Burst::default();
    for step in 0..20 {
        busy.note(10.0 + f64::from(step) * 0.5);
    }
    assert_eq!(busy.due(), Some(15.0));
    busy.clear();
    assert!(!busy.is_open());
}
