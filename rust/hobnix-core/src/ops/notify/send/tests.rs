use super::body::{category_facts, category_for, markdown};
use super::*;
use crate::system::fake::{
    FakeKernel, FakeNotifyChannels, FakeNotifyRoute, FakeScripts, FakeSystemd,
};

fn host(quiet: &str, now: &str, channels: Vec<(&str, &str)>) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_notify_channels(Box::new(FakeNotifyChannels {
        channels: channels
            .into_iter()
            .map(|(name, text)| (name.to_string(), false, text.to_string()))
            .collect(),
        ..FakeNotifyChannels::default()
    }))
    .with_notify_route(Box::new(FakeNotifyRoute {
        quiet_hours: quiet.to_string(),
        now_hm: now.to_string(),
        held: 3,
        host: "Home".to_string(),
        stamp: "2026-12-22 18:30".to_string(),
        ..FakeNotifyRoute::default()
    }))
}

fn words(args: &[&str]) -> SendWords {
    SendWords {
        args: args.iter().map(|word| (*word).to_string()).collect(),
        ..SendWords::default()
    }
}

const MAIN: &str =
    "provider=ntfy\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm,status\n";

#[test]
fn the_quiet_window_may_cross_midnight() {
    let at = |spec: &str, now: &str| is_quiet(&host(spec, now, Vec::new())).expect("read");
    assert!(at("22:00-07:00", "23:30"));
    assert!(at("22:00-07:00", "03:10"));
    assert!(!at("22:00-07:00", "07:00"));
    assert!(at("22:00-07:00", "22:00"));
    assert!(at("13:00-14:00", "13:30"));
    for off in ["", "13:30-13:30", "25:00-07:00", "22:00-7:00", "22:00"] {
        assert!(!at(off, "13:30"), "{off:?}");
    }
}

#[test]
fn categories_and_priorities_are_the_ones_of_the_script() {
    assert_eq!(category_facts("alarm"), ("rotating_light", "urgent"));
    assert_eq!(category_facts("nosuch"), ("information_source", "default"));
    assert_eq!(category_for("urgent"), "alarm");
    assert_eq!(category_for("min"), "info");
    assert_eq!(rank("loud"), 3);
    assert_eq!(class_of("lock"), "alarm");
    assert_eq!(class_of("ok"), "status");
}

#[test]
fn lines_become_bullets_and_endings_become_code() {
    assert_eq!(markdown("one"), "one");
    assert_eq!(markdown("a\nb"), "- a\n- b");
    assert_eq!(markdown("Details: hs x."), "Details: `hs x`.");
    assert_eq!(markdown("open <share>\nnext"), "- open \\<share\\>\n- next");
    assert_eq!(markdown("a\n\nb"), "a\n\nb");
    assert_eq!(markdown("**Bold**\nplain"), "**Bold**\n- plain");
}

#[test]
fn a_dry_run_names_the_channels_and_ends_without_a_line_break() {
    let machine = host("", "12:00", vec![("main", MAIN)]);
    let lines = dry_run(&machine, &words(&["Title", "Text"]))
        .expect("read")
        .expect("lines");
    assert_eq!(
        lines,
        "Would send to main:\n  title:    Title\n  priority: default\n  category: info (information_source)\n  Text\n  \n  _Home · 2026-12-22 18:30_"
    );
}

#[test]
fn unusable_words_have_no_lines_and_a_flush_counts_the_held_messages() {
    let machine = host("", "12:00", Vec::new());
    assert!(
        dry_run(&machine, &words(&["only"]))
            .expect("read")
            .is_none()
    );
    assert!(
        dry_run(&machine, &words(&["a", "b", "high", "x"]))
            .expect("read")
            .is_none()
    );
    let flush = SendWords {
        flush: true,
        ..SendWords::default()
    };
    assert_eq!(
        dry_run(&machine, &flush).expect("read").as_deref(),
        Some("held: 3 message(s)\n")
    );
}

mod deliver_tests {
    use super::*;
    use crate::ops::notify::send::deliver::send;
    use crate::system::SendAnswer;
    use crate::system::fake::Changes;

    const PHONE: &str = "provider=ntfy\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm,status,digest\nurl=https://example.org/x\n";

    fn answer(is_good: bool, said: &str) -> SendAnswer {
        SendAnswer {
            is_good,
            said: said.to_string(),
        }
    }

    fn machine(
        quiet: &str,
        sends: Vec<(&str, SendAnswer)>,
    ) -> (Host, FakeNotifyChannels, FakeNotifyRoute, Changes) {
        let channels = FakeNotifyChannels {
            channels: vec![("main".to_string(), false, PHONE.to_string())],
            sends: sends
                .into_iter()
                .map(|(name, answer)| (name.to_string(), answer))
                .collect(),
            ..FakeNotifyChannels::default()
        };
        let route = FakeNotifyRoute {
            quiet_hours: quiet.to_string(),
            now_hm: "23:30".to_string(),
            host: "Home".to_string(),
            ..FakeNotifyRoute::default()
        };
        let changes = channels.changes.clone();
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        )
        .with_notify_channels(Box::new(channels.clone()))
        .with_notify_route(Box::new(route.clone()));
        (host, channels, route, changes)
    }

    #[test]
    fn a_taken_message_is_recorded_as_ok() {
        let (host, channels, route, changes) = machine("", vec![("main", answer(true, ""))]);
        let code = send(&host, &words(&["Title", "Text"])).expect("read");
        assert_eq!(code, Some(0));
        assert_eq!(changes.calls(), ["result main ok "]);
        let sent = channels.sent.lock().expect("lock").clone();
        assert_eq!(sent, ["main\tinfo\t\tdefault\tTitle\tText"]);
        assert_eq!(
            route.journal_lines.lock().expect("lock").clone(),
            ["[default] Title: Text"]
        );
    }

    #[test]
    fn a_refused_message_keeps_its_reason_and_strict_callers_hear_of_it() {
        let (host, _, route, changes) =
            machine("", vec![("main", answer(false, "502 Bad Gateway"))]);
        let mut asked = words(&["Title", "Text"]);
        assert_eq!(send(&host, &asked).expect("read"), Some(0));
        asked.is_strict = true;
        assert_eq!(send(&host, &asked).expect("read"), Some(1));
        assert_eq!(changes.calls()[0], "result main failed 502 Bad Gateway");
        assert!(
            route
                .journal_lines
                .lock()
                .expect("lock")
                .iter()
                .any(|line| line == "could not send 'Title' to channel main: 502 Bad Gateway")
        );
    }

    #[test]
    fn a_provider_that_cannot_run_says_no_answer() {
        let (host, _, route, changes) = machine("", Vec::new());
        assert_eq!(send(&host, &words(&["T", "m"])).expect("read"), Some(0));
        assert_eq!(changes.calls(), ["result main failed no answer"]);
        // the journal line of the script holds what the provider said, which is nothing
        assert!(
            route
                .journal_lines
                .lock()
                .expect("lock")
                .contains(&"could not send 'T' to channel main: ".to_string())
        );
    }

    #[test]
    fn a_message_in_the_quiet_hours_is_held_and_the_problems_are_told() {
        let (host, channels, route, _) = machine("22:00-07:00", vec![("main", answer(true, ""))]);
        assert_eq!(send(&host, &words(&["T", "m"])).expect("read"), Some(0));
        let held = route.kept.lock().expect("lock").clone();
        assert_eq!(
            held,
            [("T".into(), "m".into(), "default".into(), "info".into())]
        );
        // `main` respects the quiet hours: nothing went out now
        assert!(channels.sent.lock().expect("lock").is_empty());
        let mut urgent = words(&["T", "m", "urgent"]);
        urgent.keys = "disk:sda".to_string();
        assert_eq!(send(&host, &urgent).expect("read"), Some(0));
        assert!(
            channels
                .changes
                .calls()
                .contains(&"told disk:sda main".to_string())
        );
    }

    #[test]
    fn unusable_words_are_none() {
        let (host, _, _, _) = machine("", Vec::new());
        assert_eq!(send(&host, &words(&["only"])).expect("read"), None);
    }
}
