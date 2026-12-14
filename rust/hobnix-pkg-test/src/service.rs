//! The service half of the harness: run a [`Service`] against `init`, events and `shutdown`, and read what it wrote.
use std::io::Cursor;
use std::sync::Arc;

use hobnix_pkg::integrations::Integration;
use hobnix_pkg::testing::FakeCtx;
use hobnix_pkg::wire::encode;
use hobnix_pkg::wire::service::{EventRow, FromCore, Init, Shutdown};
use hobnix_pkg::{Ctx, Lang};
use hobnix_pkg_service::{Service, run_answered};
use serde_json::Value;

use crate::Buffer;

/// An `init`, the events to deliver and the answers the fake host gives while the service runs.
///
/// The runner reads all lines in order: `init`, the events, then `shutdown`; the service handles each event, and ends after the last one.
/// It calls `tick` at least once, at start.
///
/// ```
/// use hobnix_pkg::{Ctx, Error};
/// use hobnix_pkg_service::{EventRow, Service};
/// use hobnix_pkg_test::ServiceRun;
///
/// struct Echo;
/// impl Service for Echo {
///     fn on_event(&mut self, ev: &EventRow, ctx: &dyn Ctx) -> Result<(), Error> {
///         ctx.log(hobnix_pkg::LogLevel::Info, &ev.subject).map_err(Error::from)
///     }
/// }
///
/// let report = ServiceRun::new("demo").event(1, "job.done", "backup").run(Echo);
/// assert_eq!(report.acks(), [1]);
/// assert!(report.ready());
/// ```
#[derive(Debug, Clone)]
pub struct ServiceRun {
    init: Init,
    events: Vec<EventRow>,
    answers: FakeCtx,
}

impl ServiceRun {
    /// A service called `name` that subscribes to nothing, with `health_interval` 30 s and language `en`.
    pub fn new(name: &str) -> Self {
        ServiceRun {
            init: Init::new(name, Lang::En, 30.0),
            events: Vec::new(),
            answers: FakeCtx::new(),
        }
    }

    /// The event kind globs of `init.subscribe`.
    #[must_use]
    pub fn subscribe(mut self, globs: &[&str]) -> Self {
        self.init.subscribe = globs.iter().map(|g| (*g).to_owned()).collect();
        self
    }

    /// The integration rows the core puts into `init`.
    #[must_use]
    pub fn integrations(mut self, rows: Vec<Integration>) -> Self {
        self.init.integrations = rows;
        self
    }

    /// One event to deliver (the id, the kind and the subject; the other fields are empty).
    #[must_use]
    pub fn event(self, id: u64, kind: &str, subject: &str) -> Self {
        self.event_row(EventRow::new(id, kind, subject))
    }

    /// One event row as it is, for a test that needs its other fields.
    #[must_use]
    pub fn event_row(mut self, row: EventRow) -> Self {
        self.events.push(row);
        self
    }

    /// The host's answers for `credential`: `FakeCtx::new().with_credential(..)`.
    #[must_use]
    pub fn answers(mut self, answers: FakeCtx) -> Self {
        self.answers = answers;
        self
    }

    /// Run `service` until the last event is handled and `shutdown` is read.
    pub fn run(self, service: impl Service) -> ServiceReport {
        let mut lines = vec![FromCore::Init(self.init)];
        lines.extend(self.events.into_iter().map(FromCore::Event));
        lines.push(FromCore::Shutdown(Shutdown::new(0)));
        // every line ends with a newline; a message that cannot be encoded is left out and the service then sees fewer lines
        let text =
            lines
                .iter()
                .filter_map(|l| encode(l).ok())
                .fold(String::new(), |mut acc, line| {
                    acc.push_str(&line);
                    acc.push('\n');
                    acc
                });
        let buffer = Buffer::default();
        let answers: Arc<dyn Ctx> = Arc::new(self.answers);
        let code = run_answered(
            Cursor::new(text.into_bytes()),
            buffer.clone(),
            answers,
            service,
        );
        ServiceReport {
            code,
            lines: buffer.lines(),
        }
    }
}

/// What a service wrote: the exit code and the lines, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceReport {
    code: u8,
    lines: Vec<Value>,
}

impl ServiceReport {
    /// The exit code (0 after `shutdown`, 1 after a failed start or a protocol error).
    pub fn code(&self) -> u8 {
        self.code
    }

    /// Every line, decoded.
    pub fn lines(&self) -> &[Value] {
        &self.lines
    }

    fn of_type<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Value> {
        self.lines
            .iter()
            .filter(move |l| l.get("type").and_then(Value::as_str) == Some(kind))
    }

    /// Whether the service sent `ready`.
    pub fn ready(&self) -> bool {
        self.of_type("ready").next().is_some()
    }

    /// The ids the service acknowledged, in order.
    pub fn acks(&self) -> Vec<u64> {
        self.of_type("ack")
            .filter_map(|l| l.get("id").and_then(Value::as_u64))
            .collect()
    }

    /// The `health` lines.
    pub fn health(&self) -> Vec<&Value> {
        self.of_type("health").collect()
    }

    /// The `emit` lines.
    pub fn emits(&self) -> Vec<&Value> {
        self.of_type("emit").collect()
    }

    /// The `log` lines.
    pub fn logs(&self) -> Vec<&Value> {
        self.of_type("log").collect()
    }

    /// The `snapshot` lines.
    pub fn snapshots(&self) -> Vec<&Value> {
        self.of_type("snapshot").collect()
    }

    /// The `rollup` lines.
    pub fn rollups(&self) -> Vec<&Value> {
        self.of_type("rollup").collect()
    }
}
