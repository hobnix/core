//! The event stream of one connection: the line that says whether it is open, then one line per item.

use super::super::events::EventHub;
use super::super::streams::{EVERY, JobStreams, LogStreams, NetmapStreams, TICK};
use super::lines::{Connection, Refusal, send};
use super::{Exchange, disabled, events};
use hobnix_core::api::socket::{
    EventsOpened, EventsRequest, JobStreamRequest, LogStreamRequest, NetmapStreamRequest, Reply,
    StreamOpened,
};
use std::io;
use std::sync::Arc;

impl Exchange {
    /// The same serving the event streams from `events` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_events(mut self, events: Option<Arc<EventHub>>) -> Exchange {
        self.events = events;
        self
    }

    /// The same following jobs with `jobs` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_jobs(mut self, jobs: Option<JobStreams>) -> Exchange {
        self.jobs = jobs;
        self
    }

    /// The same following logs with `logs` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_logs(mut self, logs: Option<LogStreams>) -> Exchange {
        self.logs = logs;
        self
    }

    /// The same following the network map with `netmap` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_netmap(mut self, netmap: Option<NetmapStreams>) -> Exchange {
        self.netmap = netmap;
        self
    }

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

    /// `job-stream`: the line that says whether the stream is open, then one line per look at the job until it ends.
    pub(super) fn job_stream(
        &self,
        connection: &mut Connection<'_>,
        request: &JobStreamRequest,
    ) -> Result<(), Refusal> {
        let (Some(signin), Some(jobs)) = (&self.signin, &self.jobs) else {
            return send(connection, &disabled());
        };
        match jobs.open(signin, request) {
            Err(refused) => send(connection, &ok_value(&refused)),
            Ok(opened) => {
                send(connection, &ok_value(&StreamOpened::Open))?;
                let mut written = Ok(());
                jobs.run(&opened, signin, request, EVERY, |line| {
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

    /// `log-stream`: the line that says whether the stream is open, then one line per batch of the log until it ends.
    pub(super) fn log_stream(
        &self,
        connection: &mut Connection<'_>,
        request: &LogStreamRequest,
    ) -> Result<(), Refusal> {
        let (Some(signin), Some(logs)) = (&self.signin, &self.logs) else {
            return send(connection, &disabled());
        };
        match logs.open(signin, request) {
            Err(refused) => send(connection, &ok_value(&refused)),
            Ok(opened) => {
                send(connection, &ok_value(&StreamOpened::Open))?;
                let mut written = Ok(());
                logs.run(opened, signin, request, TICK, |line| {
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

    /// `netmap-stream`: the line that says whether the stream is open, then one line per sample until it ends.
    pub(super) fn netmap_stream(
        &self,
        connection: &mut Connection<'_>,
        request: &NetmapStreamRequest,
    ) -> Result<(), Refusal> {
        let (Some(signin), Some(netmap)) = (&self.signin, &self.netmap) else {
            return send(connection, &disabled());
        };
        match netmap.open(signin, request) {
            Err(refused) => send(connection, &ok_value(&refused)),
            Ok(opened) => {
                send(connection, &ok_value(&StreamOpened::Open))?;
                let mut written = Ok(());
                netmap.run(&opened, signin, request, |line| {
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
pub(super) fn ok_value(value: &impl serde::Serialize) -> Reply {
    Reply::Ok {
        value: serde_json::to_value(value).unwrap_or_default(),
    }
}
