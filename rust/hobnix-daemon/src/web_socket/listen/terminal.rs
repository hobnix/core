//! The ticket and the open terminal on the exchange.

use super::super::terminal::relay::{Event, Relay};
use super::super::terminal::{Tickets, now};
use super::lines::{Connection, Refusal, send};
use super::stream::ok_value;
use super::{Exchange, disabled};
use hobnix_core::api::socket::{TerminalInput, TerminalOpenRequest, TerminalOpened};
use std::io::{self, BufRead, BufReader, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::Sender;

/// The longest line the web role may write to an open terminal (the limit of every line of the socket).
const LINE_LIMIT: u64 = 1 << 20;

impl Exchange {
    /// The same issuing terminal tickets from `terminal` and opening the terminals they are for with `relay` (None: refused with
    /// `daemon.disabled`).
    #[must_use]
    pub fn with_terminal(mut self, terminal: Option<(Arc<Tickets>, Relay)>) -> Exchange {
        (self.terminal, self.relay) = match terminal {
            Some((tickets, relay)) => (Some(tickets), Some(relay)),
            None => (None, None),
        };
        self
    }

    /// `terminal-open`: the line that says whether the terminal is open, then lines of output until it ends; the lines of the web role
    /// are read on a thread of their own.
    pub(super) fn terminal_open(
        &self,
        connection: &mut Connection<'_>,
        stream: &UnixStream,
        request: &TerminalOpenRequest,
    ) -> Result<(), Refusal> {
        let (Some(signin), Some(relay)) = (&self.signin, &self.relay) else {
            return send(connection, &disabled());
        };
        let opened = match relay.open(signin, request, now()) {
            Ok(opened) => opened,
            Err(refused) => return send(connection, &ok_value(&refused)),
        };
        send(connection, &ok_value(&TerminalOpened::Open))?;
        // the clock of the last line is over: a terminal waits for the page as long as it stays open
        stream.set_read_timeout(None).map_err(Refusal::Io)?;
        let sender = opened.sender();
        let reader = stream.try_clone();
        match reader {
            Ok(reader) => {
                std::thread::spawn(move || read_inputs(reader, &sender));
            }
            Err(_) => {
                if sender.send(Event::ClientGone).is_err() {
                    // nobody is listening
                }
            }
        }
        let mut written = Ok(());
        relay.run(opened, signin, |line| {
            send(connection, &ok_value(line)).map_err(|refusal| {
                let error = io::Error::other(refusal.to_string());
                written = Err(refusal);
                error
            })
        });
        // lets the thread that reads end
        if stream.shutdown(Shutdown::Both).is_err() {
            // the page closed it already
        }
        written
    }
}

/// Reads the lines of the web role until it closes the connection or writes one that is not a [`TerminalInput`].
fn read_inputs(stream: UnixStream, sender: &Sender<Event>) {
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        match (&mut reader).take(LINE_LIMIT).read_line(&mut line) {
            Ok(count) if count > 0 && line.ends_with('\n') => {
                match serde_json::from_str::<TerminalInput>(&line) {
                    Ok(input) => {
                        if sender.send(Event::Input(input)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            Ok(_) | Err(_) => break,
        }
    }
    if sender.send(Event::ClientGone).is_err() {
        // the loop is over
    }
}

#[cfg(test)]
mod tests;
