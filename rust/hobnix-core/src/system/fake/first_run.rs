//! A fake of the state of the first setup: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::first_run::{FirstRun, Wizard};
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`FirstRun`]; clones share the state, so a test sees what a change wrote.
#[derive(Debug, Clone, Default)]
pub struct FakeFirstRun {
    state: Arc<Mutex<Option<Wizard>>>,
    fails: bool,
}

impl FakeFirstRun {
    /// A fake in this state.
    pub fn in_state(wizard: Wizard) -> FakeFirstRun {
        FakeFirstRun {
            state: Arc::new(Mutex::new(Some(wizard))),
            fails: false,
        }
    }

    /// The same fake, whose closing fails.
    #[must_use]
    pub fn failing(self) -> FakeFirstRun {
        FakeFirstRun {
            fails: true,
            ..self
        }
    }

    /// The state now.
    pub fn now(&self) -> Wizard {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(Wizard::None)
    }
}

impl FirstRun for FakeFirstRun {
    fn wizard(&self) -> Result<Wizard, SystemError> {
        Ok(self.now())
    }

    fn close_wizard(&self) -> Result<bool, SystemError> {
        use crate::system::error::{SystemErrorKind, SystemName};
        if self.fails {
            return Err(SystemError::new(
                SystemName::FirstRun,
                "write",
                "first-run.json",
                SystemErrorKind::Refused,
            ));
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if *state == Some(Wizard::Open) {
            *state = Some(Wizard::Done);
            return Ok(true);
        }
        Ok(false)
    }
}
