//! A fake core for the tests of a command or a service (a dev dependency of a package). [`CommandRun`] runs a command, [`ServiceRun`] a service.
//!
//! Give [`CommandRun`] a request and the answers of the host (credentials, integrations), run a handler or the [`Commands`] of the
//! program, and read the [`Report`]: the exit code and every line the program wrote, as the core would read them.
//!
//! ```
//! use hobnix_pkg_command::{Failure, Success};
//! use hobnix_pkg_test::CommandRun;
//!
//! let report = CommandRun::new(&["greet"]).argv(&["Ada"]).run(|req, ctx| {
//!     let _ = ctx.progress(Some(1.0), "done");
//!     Ok::<_, Failure>(Success::text(format!("hello {}", req.argv.join(" "))))
//! });
//! assert!(report.ok());
//! assert_eq!(report.text(), Some("hello Ada"));
//! assert_eq!(report.progress().len(), 1);
//! ```
mod service;

use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex, PoisonError};

use hobnix_pkg::testing::FakeCtx;
use hobnix_pkg::{Ctx, VERSION};
use hobnix_pkg_command::{Commands, Failure, Request, Success, run_answered};
use serde_json::{Value, json};

pub use service::{ServiceReport, ServiceRun};

/// A request to a command and the answers the fake host gives while it runs.
#[derive(Debug, Clone)]
pub struct CommandRun {
    command: Vec<String>,
    argv: Vec<String>,
    lang: String,
    caller: String,
    answers: FakeCtx,
}

impl CommandRun {
    /// A request for the command `words` (`&["status"]`, or `&["pool", "list"]`), no arguments, language `en`, caller `cli`.
    pub fn new(words: &[&str]) -> Self {
        CommandRun {
            command: words.iter().map(|w| (*w).to_owned()).collect(),
            argv: Vec::new(),
            lang: "en".into(),
            caller: "cli".into(),
            answers: FakeCtx::new(),
        }
    }

    /// The arguments after the command words.
    #[must_use]
    pub fn argv(mut self, argv: &[&str]) -> Self {
        self.argv = argv.iter().map(|arg| (*arg).to_owned()).collect();
        self
    }

    /// The language of the caller (`en`, `de`).
    #[must_use]
    pub fn lang(mut self, lang: &str) -> Self {
        self.lang = lang.into();
        self
    }

    /// Who called (`cli`, `web`, `api`, `service`).
    #[must_use]
    pub fn caller(mut self, caller: &str) -> Self {
        self.caller = caller.into();
        self
    }

    /// The host's answers: `FakeCtx::new().with_credential(..).with_integrations(..)`. Its recorded calls stay empty; the lines of the
    /// run are in the [`Report`].
    #[must_use]
    pub fn answers(mut self, answers: FakeCtx) -> Self {
        self.answers = answers;
        self
    }

    /// Run `handler` as the runner of the SDK would.
    pub fn run<F>(self, handler: F) -> Report
    where
        F: FnOnce(&Request, &dyn Ctx) -> Result<Success, Failure>,
    {
        let (mut input, buffer, answers) = self.parts();
        let code = run_answered(&mut input, buffer.clone(), answers, handler);
        buffer.report(code)
    }

    /// Run the command this request names through the generated dispatch of `commands`.
    pub fn run_commands(self, commands: &Commands) -> Report {
        let (mut input, buffer, answers) = self.parts();
        let code = commands.run_answered(&mut input, buffer.clone(), answers);
        buffer.report(code)
    }

    fn parts(self) -> (Cursor<Vec<u8>>, Buffer, Arc<dyn Ctx>) {
        let line = json!({
            "v": VERSION, "type": "request", "id": "0123456789abcdef",
            "command": self.command, "argv": self.argv,
            "lang": self.lang, "caller": self.caller, "timeout_ms": 30000,
        });
        let input = Cursor::new(format!("{line}\n").into_bytes());
        (input, Buffer::default(), Arc::new(self.answers))
    }
}

#[derive(Clone, Default)]
pub(crate) struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buffer {
    /// The lines written so far, each decoded (`Null` for a line that is not JSON).
    pub(crate) fn lines(&self) -> Vec<Value> {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or(Value::Null))
            .collect()
    }

    fn report(&self, code: u8) -> Report {
        Report {
            code,
            lines: self.lines(),
        }
    }
}

/// What a run wrote: the exit code and the lines, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    code: u8,
    lines: Vec<Value>,
}

impl Report {
    /// The exit code (0 for `ok`, 1 otherwise).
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
            .filter(move |line| line.get("type").and_then(Value::as_str) == Some(kind))
    }

    /// The `result` line; `Null` when the program wrote none.
    pub fn result(&self) -> &Value {
        self.of_type("result").next().unwrap_or(&Value::Null)
    }

    /// Whether the result is `ok`.
    pub fn ok(&self) -> bool {
        self.result().get("ok") == Some(&Value::Bool(true))
    }

    /// `data` of an `ok` result.
    pub fn data(&self) -> Option<&Value> {
        self.result().get("data")
    }

    /// `text` of an `ok` result.
    pub fn text(&self) -> Option<&str> {
        self.result().get("text").and_then(Value::as_str)
    }

    /// The error code of a failed result (`not_found`, `bad_request`, ...).
    pub fn error_code(&self) -> Option<&str> {
        self.result()
            .get("error")?
            .get("code")
            .and_then(Value::as_str)
    }

    /// The `event` lines.
    pub fn events(&self) -> Vec<&Value> {
        self.of_type("event").collect()
    }

    /// The `log` lines.
    pub fn logs(&self) -> Vec<&Value> {
        self.of_type("log").collect()
    }

    /// The `progress` lines.
    pub fn progress(&self) -> Vec<&Value> {
        self.of_type("progress").collect()
    }
}
