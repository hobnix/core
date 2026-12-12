//! The event stream of one connection: the line that says whether it is open, then one line per item.

use super::lines::{Connection, Refusal, send};
use super::{Exchange, disabled, events};
use hobnix_core::api::socket::{EventsOpened, EventsRequest, Reply};
use std::io;

impl Exchange {
    /// `events`: the line that says whether the stream is open, then one line per item until a write fails, the session ends or the
    /// stream is old.
    pub(super) fn stream(
        &self,
        connection: &mut Connection<'_>,
        request: &EventsRequest,
    ) -> Result<(), Refusal> {
        let (Some(signin), Some(hub)) = (&self.signin, &self.events) else {
            return send(connection, &disabled());
        };
        match hub.open_for(signin, request) {
            Err(refused) => send(connection, &ok_value(&refused)),
            Ok(opened) => {
                send(connection, &ok_value(&EventsOpened::Open))?;
                let mut written = Ok(());
                events::run(opened, signin, request, events::PING, |line| {
                    send(connection, &ok_value(line)).map_err(|refusal| {
                        let error = io::Error::other(refusal.to_string());
                        written = Err(refusal);
                        error
                    })
                });
                written
            }
        }
    }
}

/// `value` as the reply that carries it.
fn ok_value(value: &impl serde::Serialize) -> Reply {
    Reply::Ok {
        value: serde_json::to_value(value).unwrap_or_default(),
    }
}
