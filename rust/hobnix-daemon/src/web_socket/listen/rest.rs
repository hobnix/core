//! The small routes on the exchange.

use super::super::auth::Signin;
use super::super::pair::Pair;
use super::super::rest::RestStore;
use super::{Exchange, disabled, events};
use hobnix_core::api::socket::{Reply, Request};
use serde_json::Value;

impl Exchange {
    /// The same answering the pairing door with `pair` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_pair(mut self, pair: Option<Pair>) -> Exchange {
        self.pair = pair;
        self
    }

    /// The same answering the small routes (`GET /api/settings-layout`, `/api/changes/seen`) with `rest` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_rest(mut self, rest: Option<RestStore>) -> Exchange {
        self.rest = rest;
        self
    }

    /// The reply made by `run` from the sign-in and `store`; `daemon.disabled` while either is not there.
    pub(super) fn within<S>(
        &self,
        store: Option<&S>,
        run: impl FnOnce(&Signin, &S) -> serde_json::Result<Value>,
    ) -> Reply {
        match (&self.signin, store) {
            (Some(signin), Some(store)) => Reply::Ok {
                value: run(signin, store).unwrap_or_default(),
            },
            _ => disabled(),
        }
    }

    /// The reply to a line of the live state or the events; a stream is many lines, `serve` writes it and `answer` never does.
    pub(super) fn answer_later(&self, request: Request) -> Reply {
        match request {
            Request::LiveRefresh(request) => self.within(self.live.as_ref(), |signin, live| {
                serde_json::to_value(live.refresh(signin, &request))
            }),
            Request::LiveSample(request) => self.within(self.live.as_ref(), |signin, live| {
                serde_json::to_value(live.sample(signin, &request))
            }),
            Request::EventsSubscribe(request) => self
                .within(self.events.as_deref(), |signin, hub| {
                    serde_json::to_value(events::subscribe(hub, signin, &request))
                }),
            Request::Events(_)
            | Request::JobStream(_)
            | Request::LogStream(_)
            | Request::NetmapStream(_)
            | Request::TerminalOpen(_)
            | Request::Page
            | Request::Facts
            | Request::Auth(_)
            | Request::Read(_)
            | Request::Plan(_)
            | Request::Start(_)
            | Request::TerminalTicket(_)
            | Request::Rest(_)
            | Request::Pair(_)
            | Request::Signin(_) => disabled(),
        }
    }
}
