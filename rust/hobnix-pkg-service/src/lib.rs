//! Service extensions (ADR 0011): one supervised process, JSON lines both ways (docs/api/ext-service-v1.schema.json). The base types
//! (`Ctx`, `Event`, `LogLevel`, `Error`) are in `hobnix-pkg`.
//!
//! Implement [`Service`] and call [`run`]. The runner reads `init`, calls [`Service::start`], sends `ready`, then loops: it calls
//! [`Service::tick`] and sends `health` at least every `health_interval` (half of it, so one late tick is not a missed heartbeat),
//! passes each `event` to [`Service::on_event`] and sends the `ack` when that returns `Ok`, and returns when the core sends `shutdown`
//! or closes stdin. Events are delivered at least once: `on_event` must be idempotent (use `EventRow::id` as the key).
//!
//! **Before `ready`.** The protocol allows nothing but `ready` first. What `start`, or a thread it started, writes through the SDK
//! before that (`log`, `emit`, `rollup`, `snapshot`) returns at once, is held back and follows `ready` in the order it was written, so
//! `start` may wait for such a thread. At most 1000 messages and 4 MiB of lines are held: a newer message that does not fit is
//! dropped (the call still returns `Ok`), and a `log` line after `ready` says how many were dropped. When `start` fails or panics,
//! none of them is sent: the SDK writes the held `log` lines to stderr, only counts the other messages there, and later writes fail
//! with `NotConnected`. What is held is lost when the process ends without unwinding (the core kills a `start` that takes too long,
//! `std::process::exit`, `panic = "abort"`).
//!
//! **stderr.** Today the core's bridge discards the stderr of a service (hobnix/core issue #1368), so nothing that the SDK or the
//! service writes there can be seen on a server.
//!
//! A slow `on_event` or `tick` delays the heartbeat; keep them short or hand work to your own threads (`Ctx::shared` gives a handle that
//! moves to another thread).

mod output;

use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use hobnix_pkg::integrations::Integration;
use hobnix_pkg::wire::service::{
    Ack, FromCore, FromService, HEALTH_TEXT_MAX, Rollup, SNAPSHOT_MAX, Snapshot, is_rollup_user,
    is_snapshot_topic,
};
use hobnix_pkg::wire::{self, Decoded, Log, ProtocolError};
use hobnix_pkg::{Ctx, Error, Event, LogLevel, Secret};
use serde_json::Value;

pub use hobnix_pkg::Lang;
pub use hobnix_pkg::wire::service::{EventRow, Health, Init};

use crate::output::{AbandonOnDrop, Output};

/// What a service does; every method has a default, so implement only what you need.
pub trait Service {
    /// Called once after `init`, before `ready`. What is written through `ctx` here is sent after `ready` (see "Before `ready`" in
    /// the crate text).
    ///
    /// # Errors
    /// Return one when the service cannot run: the process ends with status 1 (the core marks the start failed), and the error and its
    /// causes go to stderr. The default never fails.
    fn start(&mut self, _init: &Init, _ctx: &dyn Ctx) -> Result<(), Error> {
        Ok(())
    }
    /// Handle one event. `Ok` sends the `ack`.
    ///
    /// # Errors
    /// Return one when the event could not be handled: the runner logs the error with its causes, sends no ack and keeps going. The
    /// event comes again after a restart, and the core stops delivering when 100 events are unacknowledged, so a service that cannot
    /// handle events should report `Health::degraded` from [`Service::tick`]. The default never fails.
    fn on_event(&mut self, _event: &EventRow, _ctx: &dyn Ctx) -> Result<(), Error> {
        Ok(())
    }
    /// Called at startup and then every half `health_interval`: do periodic work (a collector reads and sends a snapshot here) and
    /// say how the service is.
    fn tick(&mut self, _ctx: &dyn Ctx) -> Health {
        Health::ok()
    }
}

/// The stdin/stdout side of [`Ctx`] for a service: `log`, `emit`, `rollup` and `snapshot` lines on stdout.
#[derive(Clone)]
struct StdioCtx {
    out: Output,
    integrations: Arc<[Integration]>,
    /// Where `credential` is answered from instead of `$CREDENTIALS_DIRECTORY` (tests, [`run_answered`]).
    answers: Option<Arc<dyn Ctx>>,
}

/// A write error as the `io::Error` the [`Ctx`] methods return: a refused message is `InvalidInput`.
fn to_io(error: ProtocolError) -> io::Error {
    match error {
        ProtocolError::Io(error) => error,
        ProtocolError::Encode(error) => io::Error::other(error),
        refused @ (ProtocolError::NotJson(_)
        | ProtocolError::UnsupportedVersion(_)
        | ProtocolError::MissingType
        | ProtocolError::Invalid { .. }
        | ProtocolError::TooLong
        | _) => io::Error::new(io::ErrorKind::InvalidInput, refused.to_string()),
    }
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

impl StdioCtx {
    fn send(&self, msg: &FromService) -> io::Result<()> {
        self.out.send(msg).map_err(to_io)
    }
}

impl Ctx for StdioCtx {
    fn credential(&self, name: &str, provider: &str) -> Option<Secret> {
        match &self.answers {
            Some(answers) => answers.credential(name, provider),
            None => hobnix_pkg::credentials::credential_for(name, provider),
        }
    }
    fn secret(&self, name: &str) -> Option<Secret> {
        match &self.answers {
            Some(answers) => answers.secret(name),
            None => hobnix_pkg::credentials::secret(name),
        }
    }
    fn integrations(&self) -> &[Integration] {
        &self.integrations
    }
    /// The core allows 50 a minute per service and only kinds of the manifest's `[[events]]`.
    fn emit(&self, ev: &Event) -> io::Result<()> {
        if !wire::is_event_kind(&ev.kind) {
            return Err(invalid("event kind must look like pkg.<package>.<kind>"));
        }
        self.send(&FromService::Emit(ev.clone()))
    }
    fn log(&self, level: LogLevel, text: &str) -> io::Result<()> {
        self.send(&FromService::Log(Log::new(level, text)))
    }
    fn progress(&self, _fraction: Option<f64>, _text: &str) -> io::Result<()> {
        Ok(())
    }
    /// The core does it, only for a `kind` of this package declared in `[[events]]` with `retention = "metric"`; others are dropped
    /// with a warning. Counts against the emit limit.
    fn rollup(&self, kind: &str, user: &str, n: f64, sum: f64) -> io::Result<()> {
        if !is_rollup_user(user) {
            return Err(invalid(
                "user must be 1 to 64 characters of A-Za-z0-9 and _ . @ -, starting with a letter or digit",
            ));
        }
        self.send(&FromService::Rollup(Rollup::new(kind, user, n, sum)))
    }
    /// Replaces the previous state of `topic`.
    fn snapshot(&self, topic: &str, data: Value) -> io::Result<()> {
        if !is_snapshot_topic(topic) {
            return Err(invalid(
                "topic must be 1 to 60 characters of a-z, 0-9 and -",
            ));
        }
        let size = serde_json::to_vec(&data).map_err(io::Error::other)?.len();
        if size > SNAPSHOT_MAX {
            return Err(invalid("snapshot larger than 256 KiB"));
        }
        self.send(&FromService::Snapshot(Snapshot::new(topic, data)))
    }
    fn shared(&self) -> Arc<dyn Ctx> {
        Arc::new(self.clone())
    }
}

/// Run the service against stdin/stdout. Returns the exit code: 0 after `shutdown` or end of stdin, 1 after a protocol error.
pub fn run(service: impl Service) -> std::process::ExitCode {
    let code = run_with(io::BufReader::new(io::stdin()), io::stdout(), service);
    std::process::ExitCode::from(code)
}

enum Msg {
    Event(EventRow),
    Shutdown,
    Eof,
    Bad(String),
}

/// [`run`] over any reader and writer (for tests).
pub fn run_with(
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
    service: impl Service,
) -> u8 {
    run_inner(input, output, None, service)
}

/// [`run_with`] where `credential` is answered by `answers` (a `FakeCtx` of `hobnix_pkg::testing`); the integrations still come from `init`.
/// This is the hook of the `hobnix-pkg-test` crate.
pub fn run_answered(
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
    answers: Arc<dyn Ctx>,
    service: impl Service,
) -> u8 {
    run_inner(input, output, Some(answers), service)
}

fn run_inner(
    mut input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
    answers: Option<Arc<dyn Ctx>>,
    mut service: impl Service,
) -> u8 {
    let out = Output::new(output);
    // Before `ready` only `ready` may be written, so a failure here is reported on stderr only.
    let init = match read_init(&mut input) {
        Ok(init) => init,
        Err(error) => return die(&error),
    };
    let ctx = StdioCtx {
        out: out.clone(),
        integrations: init.integrations.clone().into(),
        answers,
    };
    let unready = AbandonOnDrop(&out);
    if let Err(error) = service.start(&init, &ctx) {
        // first what was held, so that the reason stays the last line
        out.abandon(&mut io::stderr());
        return die(&format!("start failed: {}", error.chain()));
    }
    if out.ready().is_err() {
        return 1;
    }
    drop(unready);
    let rx = spawn_reader(input);
    let period = Duration::from_secs_f64((init.health_interval / 2.0).clamp(0.05, 150.0));
    let mut next_tick = Instant::now();
    loop {
        if Instant::now() >= next_tick {
            if send_health(&out, service.tick(&ctx)).is_err() {
                return 1;
            }
            next_tick = Instant::now() + period;
        }
        match rx.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
            Ok(Msg::Event(ev)) => {
                if handle(&mut service, &ev, &ctx).is_err() {
                    return 1;
                }
            }
            Ok(Msg::Shutdown | Msg::Eof) | Err(RecvTimeoutError::Disconnected) => return 0,
            Ok(Msg::Bad(error)) => return die(&error),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// One event: the `ack` when the service handled it, else a log line. Fails only when the ack cannot be written.
fn handle(service: &mut impl Service, ev: &EventRow, ctx: &StdioCtx) -> io::Result<()> {
    match service.on_event(ev, ctx) {
        Ok(()) => ctx.send(&FromService::Ack(Ack::new(ev.id))),
        Err(error) => {
            let text = format!("event {} not handled: {}", ev.id, error.chain());
            // This line cannot be written only when stdout is gone. The service goes on either way: the next `health` or `ack` line
            // cannot be written then either, and that ends the run.
            match ctx.log(LogLevel::Error, &text) {
                Ok(()) | Err(_) => Ok(()),
            }
        }
    }
}

/// The first line, which must be `init`; the error is the stderr text.
fn read_init(input: &mut impl BufRead) -> Result<Init, String> {
    let line = match wire::read_line(input) {
        Ok(Some(line)) => line,
        Ok(None) => return Err("stdin closed before init".into()),
        Err(ProtocolError::TooLong) => return Err("init longer than 1 MiB".into()),
        Err(error) => return Err(format!("cannot read init: {}", to_io(error))),
    };
    match wire::decode::<FromCore>(&line) {
        Ok(Decoded::Message(FromCore::Init(init))) => Ok(init),
        Err(ProtocolError::Invalid {
            message_type,
            source,
        }) if message_type == "init" => Err(format!("invalid init: {source}")),
        Err(error @ (ProtocolError::NotJson(_) | ProtocolError::UnsupportedVersion(_))) => {
            Err(bad_line(&error))
        }
        _ => Err("expected a init message".into()),
    }
}

/// The stderr text of a line that is not JSON or not version 1.
fn bad_line(error: &ProtocolError) -> String {
    if matches!(error, ProtocolError::UnsupportedVersion(_)) {
        "unsupported protocol version (this SDK speaks 1)".into()
    } else {
        "a line that is not JSON".into()
    }
}

/// Reads stdin on its own thread so `tick` keeps its period while no line comes. It ends after the first message that is not an
/// event, or when the receiver is gone.
fn spawn_reader(mut input: impl BufRead + Send + 'static) -> mpsc::Receiver<Msg> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        loop {
            let msg = match wire::read_line(&mut input) {
                Ok(None) | Err(ProtocolError::Io(_)) => Msg::Eof,
                Err(_) => Msg::Bad("line longer than 1 MiB".into()),
                Ok(Some(line)) => match classify(&line) {
                    Some(message) => message,
                    // a type this version does not know: ignored (ADR 0010 rule 3)
                    None => continue,
                },
            };
            let last = !matches!(msg, Msg::Event(_));
            if tx.send(msg).is_err() || last {
                break;
            }
        }
    });
    rx
}

/// One line after `init`: `None` for a line that is not for this loop (`init` twice, a type of a later minor version, no type).
fn classify(line: &str) -> Option<Msg> {
    match wire::decode::<FromCore>(line) {
        Ok(Decoded::Message(FromCore::Event(event))) => Some(Msg::Event(event)),
        // the core wants the service gone: a shutdown line with odd fields still is one
        Ok(Decoded::Message(FromCore::Shutdown(_))) => Some(Msg::Shutdown),
        Err(ProtocolError::Invalid { message_type, .. }) if message_type == "shutdown" => {
            Some(Msg::Shutdown)
        }
        Err(ProtocolError::Invalid {
            message_type,
            source,
        }) if message_type == "event" => Some(Msg::Bad(format!("invalid event: {source}"))),
        Err(error @ (ProtocolError::NotJson(_) | ProtocolError::UnsupportedVersion(_))) => {
            Some(Msg::Bad(bad_line(&error)))
        }
        _ => None,
    }
}

fn send_health(out: &Output, health: Health) -> Result<(), ProtocolError> {
    let text = health
        .text
        .map(|text| wire::truncate(&text, HEALTH_TEXT_MAX));
    out.send(&FromService::Health(Health {
        ok: health.ok,
        text,
    }))
}

/// The one error line on stderr and exit status 1 (the bridge discards a service's stderr today, #1368).
fn die(reason: &str) -> u8 {
    // The status says that the service failed, with or without the line: when stderr cannot be written, no place is left to say why.
    match writeln!(io::stderr(), "hobnix-pkg-service: {reason}") {
        Ok(()) | Err(_) => 1,
    }
}
