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
    }))
}

fn words(args: &[&str]) -> SendWords {
    SendWords {
        flush: false,
        category: String::new(),
        args: args.iter().map(|word| (*word).to_string()).collect(),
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
