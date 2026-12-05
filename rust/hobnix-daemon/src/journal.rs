//! The daemon's lines in the journal: one line each on standard error, in the form of [`hobnix_core::log`] (systemd reads the `<P>`
//! prefix as the priority).

use hobnix_core::log::{self, Level};
use std::io::{self, Write};

/// Where the daemon writes its lines, and how chatty it is (read once at start, `HOBNIX_LOG`).
#[derive(Debug, Clone, Copy)]
pub struct Journal {
    max: Level,
}

impl Journal {
    /// A journal that writes the lines of `max` and the more serious ones.
    pub fn new(max: Level) -> Journal {
        Journal { max }
    }

    /// Writes `event` with its fields as one line, when `level` is wanted.
    pub fn write(self, level: Level, event: &str, fields: &[(&str, &str)]) {
        if !log::enabled(level, self.max) {
            return;
        }
        let line = log::format(level, event, fields);
        // A line that cannot be written is lost: the journal is the only place that could say so, and the daemon's work does not
        // depend on it.
        writeln!(io::stderr().lock(), "{line}").unwrap_or_default();
    }
}
