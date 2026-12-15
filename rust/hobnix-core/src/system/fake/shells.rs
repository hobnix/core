//! A fake of the shells of the browser terminal: what was started and signalled is kept, and nothing runs.

use super::held;
use crate::system::error::SystemError;
use crate::system::shells::{Shell, ShellSignal, Shells};
use crate::terminal::Programs;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The fake [`Shells`].
#[derive(Debug, Clone, Default)]
pub struct FakeShells {
    /// Where the programs are; None: there is no `systemd-run`.
    pub programs: Option<Programs>,
    /// What happened, in order: `start <argv words>`, `run <argv words>`, `signal <name>`, `close`.
    pub events: Arc<Mutex<Vec<String>>>,
    /// The terminals the shells were started with, kept so that the other end stays open.
    pub terminals: Arc<Mutex<Vec<OwnedFd>>>,
}

impl Shells for FakeShells {
    fn programs(&self) -> Option<Programs> {
        self.programs.clone()
    }

    fn start_shell(
        &self,
        argv: &[String],
        terminal: OwnedFd,
    ) -> Result<Box<dyn Shell>, SystemError> {
        held(&self.events).push(format!("start {}", argv.join(" ")));
        held(&self.terminals).push(terminal);
        Ok(Box::new(FakeShell {
            events: Arc::clone(&self.events),
        }))
    }

    fn stop_unit(&self, unit: &str) {
        held(&self.events).push(format!("stop_unit {unit}"));
    }

    fn run_quietly(&self, argv: &[String], _limit: Duration) {
        held(&self.events).push(format!("run {}", argv.join(" ")));
    }
}

#[derive(Debug)]
struct FakeShell {
    events: Arc<Mutex<Vec<String>>>,
}

impl Shell for FakeShell {
    fn has_ended(&mut self) -> bool {
        false
    }

    fn signal(&mut self, signal: ShellSignal) -> Result<(), SystemError> {
        held(&self.events).push(format!("signal {signal:?}"));
        Ok(())
    }

    fn close(self: Box<Self>, _wait: Duration) {
        held(&self.events).push("close".to_owned());
    }
}
