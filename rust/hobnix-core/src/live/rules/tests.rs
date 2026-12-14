use super::*;
use crate::live::topics::parse;

fn doc(payload: &str, rc: i64, err: Option<&str>) -> Document {
    Document {
        payload: payload.to_string(),
        rc,
        err: err.map(str::to_string),
        generation: 1,
        updated: 5,
        ts_err: None,
    }
}

#[test]
fn clean_makes_one_short_line() {
    assert_eq!(clean("a\nb\tc\u{1b}d"), "a b c d");
    assert_eq!(clean(&"x".repeat(300)).len(), 200);
    assert_eq!(clean("ä ok"), "ä ok");
}

#[test]
fn a_first_read_and_a_changed_read_are_put_and_the_same_read_is_nothing() {
    assert_eq!(verdict(None, 0, "a", "").write, Write::Put);
    assert_eq!(
        verdict(Some(&doc("a", 0, None)), 0, "b", "").write,
        Write::Put
    );
    assert_eq!(
        verdict(Some(&doc("a", 0, None)), 1, "a", "").write,
        Write::Put
    );
    let same = verdict(Some(&doc("a", 0, None)), 0, "a", "");
    assert_eq!(
        (same.write, same.events, same.failing),
        (Write::Nothing, vec![], false)
    );
}

#[test]
fn a_read_after_a_failure_recovers() {
    let back = verdict(Some(&doc("a", 0, Some("boom"))), 0, "a", "");
    assert_eq!(back.write, Write::Put);
    assert_eq!(back.events, [Event::Recovered]);
}

#[test]
fn a_failure_is_told_once() {
    let first = verdict(Some(&doc("a", 0, None)), 3, "", "bad\nthing");
    assert_eq!(first.write, Write::Fail("bad thing".to_string()));
    assert_eq!(
        first.events,
        [Event::Failed {
            rc: 3,
            text: "bad thing".to_string()
        }]
    );
    assert!(first.failing);
    let again = verdict(Some(&doc("a", 3, Some("bad thing"))), 3, "", "bad\nthing");
    assert_eq!(
        (again.write, again.events.len(), again.failing),
        (Write::Nothing, 0, true)
    );
    // another text or code is written, but not told again
    let other = verdict(Some(&doc("a", 3, Some("bad thing"))), 4, "", "worse");
    assert_eq!(
        (other.write, other.events.len()),
        (Write::Fail("worse".to_string()), 0)
    );
    // a topic that never worked, no text
    let none = verdict(None, 1, "", "");
    assert_eq!(none.write, Write::Fail("no output".to_string()));
    assert_eq!(none.events.len(), 1);
}

fn topic(row: &str) -> Topic {
    parse(row).expect("row").remove(0)
}

fn standing(leased: bool, failing: bool, took_ms: u64, load: f64) -> Standing {
    Standing {
        leased,
        failing,
        took_ms,
        load,
    }
}

#[test]
fn the_stretch_stays_between_one_and_ten() {
    let pacing = Pacing::default();
    assert!((pacing.stretch(0.1) - 1.0).abs() < f64::EPSILON);
    assert!((pacing.stretch(1.0) - 2.0).abs() < f64::EPSILON);
    assert!((pacing.stretch(99.0) - 10.0).abs() < f64::EPSILON);
}

#[test]
fn the_gap_is_the_base_or_duty_times_the_read() {
    let pacing = Pacing::default();
    assert!((pacing.gap(0, 5.0) - 5.0).abs() < f64::EPSILON);
    assert!((pacing.gap(2000, 5.0) - 20.0).abs() < f64::EPSILON);
}

#[test]
fn a_topic_nobody_watches_waits_its_idle_interval_unstretched() {
    let pacing = Pacing::default();
    let demand = topic("a\tx\t10\trun\t-\t-\t-\t-\tidle:120\n");
    assert_eq!(Pacing::pace(&demand, standing(false, false, 0, 0.0)), 120);
    assert!(
        (pacing.wait_for(&demand, standing(false, false, 0, 5.0)) - 120.0).abs() < f64::EPSILON
    );
    // leased or failing: its own interval, stretched
    assert!((pacing.wait_for(&demand, standing(true, false, 0, 1.0)) - 20.0).abs() < f64::EPSILON);
    assert!((pacing.wait_for(&demand, standing(false, true, 0, 0.0)) - 10.0).abs() < f64::EPSILON);
    // an idle interval shorter than the interval does not shorten it
    let odd = topic("b\tx\t30\trun\t-\t-\t-\t-\tidle:5\n");
    assert_eq!(Pacing::pace(&odd, standing(false, false, 0, 0.0)), 30);
    // a slow read pushes the wait out by its duty
    let plain = topic("c\tx\t5\n");
    assert!(
        (pacing.wait_for(&plain, standing(false, false, 3000, 0.0)) - 30.0).abs() < f64::EPSILON
    );
}

fn table() -> Vec<Topic> {
    parse(
        "a\tx\t5\trun\t-\tdisks\n\
         b\tx\t5\trun\t-\tany\n\
         c\tx\t5\trun\t-\tdisks,any\t-\t-\tidle:60\n\
         d\tx\t5\trun\t-\tshares\n",
    )
    .expect("table")
}

fn names(woken: &[Woken]) -> Vec<(&str, bool)> {
    woken.iter().map(|w| (w.name.as_str(), w.hard)).collect()
}

#[test]
fn a_request_word_is_all_a_group_or_a_topic() {
    assert_eq!(Request::parse("*"), Request::All);
    assert_eq!(
        Request::parse("@disks"),
        Request::Group("disks".to_string())
    );
    assert_eq!(
        Request::parse("status"),
        Request::Topic("status".to_string())
    );
}

#[test]
fn a_group_wakes_its_topics_hard_and_any_soft() {
    let (woken, skipped) = wake(&Request::Group("disks".to_string()), &table(), |_| false);
    assert_eq!(names(&woken), [("a", true), ("b", false), ("c", true)]);
    assert_eq!(skipped, 0);
    let (rest, _) = wake(&Request::Group("none".to_string()), &table(), |_| false);
    assert_eq!(names(&rest), [("b", false), ("c", false)]);
}

#[test]
fn a_group_passes_an_idle_demand_topic_by_but_a_name_does_not() {
    let idle = |topic: &Topic| topic.idle.is_some();
    let (woken, skipped) = wake(&Request::Group("disks".to_string()), &table(), idle);
    assert_eq!(names(&woken), [("a", true), ("b", false)]);
    assert_eq!(skipped, 1);
    assert_eq!(
        names(&wake(&Request::Topic("c".to_string()), &table(), idle).0),
        [("c", true)]
    );
    assert_eq!(wake(&Request::All, &table(), idle).0.len(), 4);
    let named = Request::Names(["a".to_string(), "d".to_string()].into());
    assert_eq!(
        names(&wake(&named, &table(), idle).0),
        [("a", true), ("d", true)]
    );
}
