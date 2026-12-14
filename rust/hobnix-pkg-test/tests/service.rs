//! The service half of the harness against a small service: acks, emits, a failing event, a failing start, credentials.
use hobnix_pkg::testing::FakeCtx;
use hobnix_pkg::{Ctx, Error, Event, LogLevel};
use hobnix_pkg_service::{EventRow, Health, Init, Service};
use hobnix_pkg_test::ServiceRun;
use serde_json::json;

#[derive(Default)]
struct Counter {
    seen: usize,
}

impl Service for Counter {
    fn on_event(&mut self, ev: &EventRow, ctx: &dyn Ctx) -> Result<(), Error> {
        if ev.subject == "bad" {
            return Err(Error::failed("cannot"));
        }
        self.seen += 1;
        ctx.emit(&Event::new("pkg.demo.seen", &ev.subject))
            .map_err(Error::from)
    }
    fn tick(&mut self, ctx: &dyn Ctx) -> Health {
        match ctx.snapshot("count", json!({ "seen": self.seen })) {
            Ok(()) => Health::ok(),
            Err(error) => Health::degraded(error.to_string()),
        }
    }
}

#[test]
fn events_are_acked_and_emit_lines_follow() {
    let report = ServiceRun::new("demo")
        .subscribe(&["job.*"])
        .event(1, "job.done", "a")
        .event(2, "job.done", "b")
        .run(Counter::default());
    assert_eq!(report.code(), 0);
    assert!(report.ready());
    assert_eq!(report.acks(), [1, 2]);
    assert_eq!(report.emits().len(), 2);
    assert!(!report.health().is_empty());
    assert_eq!(report.snapshots()[0]["topic"], "count");
}

#[test]
fn a_failed_event_gets_no_ack_and_a_log_line() {
    let report = ServiceRun::new("demo")
        .event(1, "job.done", "bad")
        .event(2, "job.done", "ok")
        .run(Counter::default());
    assert_eq!(report.acks(), [2]);
    let log = report.logs();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["level"], "error");
}

struct FailsToStart;
impl Service for FailsToStart {
    fn start(&mut self, _: &Init, _: &dyn Ctx) -> Result<(), Error> {
        Err(Error::failed("no key"))
    }
}

#[test]
fn a_failed_start_ends_with_status_one_and_no_ready() {
    let report = ServiceRun::new("demo").run(FailsToStart);
    assert_eq!(report.code(), 1);
    assert!(!report.ready());
}

struct NeedsKey;
impl Service for NeedsKey {
    fn start(&mut self, _: &Init, ctx: &dyn Ctx) -> Result<(), Error> {
        let key = ctx.credential("media", "radarr");
        ctx.log(
            LogLevel::Info,
            if key.is_some() { "has key" } else { "no key" },
        )
        .map_err(Error::from)
    }
}

#[test]
fn credentials_come_from_the_fake_and_never_into_a_line() {
    let answers = FakeCtx::new().with_credential("media", "radarr", "SECRET");
    let report = ServiceRun::new("demo").answers(answers).run(NeedsKey);
    assert_eq!(report.logs()[0]["text"], "has key");
    assert!(!format!("{:?}", report.lines()).contains("SECRET"));
    let none = ServiceRun::new("demo").run(NeedsKey);
    assert_eq!(none.logs()[0]["text"], "no key");
}
