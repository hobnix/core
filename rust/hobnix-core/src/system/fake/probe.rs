//! A fake of the look at an app: what a test puts in is what it gets, and every look is written down.

use crate::system::Probe;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The fake [`Probe`].
#[derive(Debug, Clone, Default)]
pub struct FakeProbe {
    /// The targets that answer, written `address:port` for a port and `address:port/path` for a page.
    pub answering: BTreeSet<String>,
    /// Every look, in order, as `tcp address:port <seconds>` or `http address:port/path <seconds>`. Clones share it.
    pub looks: Arc<Mutex<Vec<String>>>,
}

impl FakeProbe {
    fn note(&self, line: String) {
        self.looks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(line);
    }

    /// The looks so far.
    pub fn seen(&self) -> Vec<String> {
        self.looks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Probe for FakeProbe {
    fn is_port_open(&self, address: &str, port: u16, limit: Duration) -> bool {
        let target = format!("{address}:{port}");
        self.note(format!("tcp {target} {}", limit.as_secs()));
        self.answering.contains(&target)
    }

    fn is_page_answering(&self, address: &str, port: u16, path: &str, limit: Duration) -> bool {
        let target = format!("{address}:{port}{path}");
        self.note(format!("http {target} {}", limit.as_secs()));
        self.answering.contains(&target)
    }
}
