//! The ticket of the browser terminal on the exchange.

use super::super::terminal::Tickets;
use super::Exchange;

impl Exchange {
    /// The same issuing terminal tickets from `terminal` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_terminal(mut self, terminal: Option<Tickets>) -> Exchange {
        self.terminal = terminal;
        self
    }
}
