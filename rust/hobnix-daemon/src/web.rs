//! The web role `hobnixd web` (ADR 0037, hobnix/core#1429): it owns the web port and forwards every route that Rust does not serve to
//! `web-serve.py` on its Unix socket. It runs without root (from #1429 step 4), so every decision about who may do what stays with
//! `web-serve.py` and the daemon. The route groups listed in `webRustRoutes` are served here (the skeleton from step 6). Its start file is
//! written by root before the unit starts (`hobnixd web-values`, [`write_start_values`]).
//!
//! The listener binds exactly the IPv4 address and port of web-serve.py today (`HS_WEB_BIND`, `HS_WEB_PORT`): no other listener, no
//! IPv6 and no TLS (ADR 0037 rules 1 and 14).

mod changes;
mod client;
mod config;
mod csp;
pub mod daemon;
mod dumps;
mod events;
mod forward;
mod groups;
mod hello;
mod host;
mod listen;
mod live;
mod reads;
mod reply;
mod rest;
mod signin;
mod skeleton;
mod static_files;
mod streams;
mod terminal;
mod terminal_ws;
mod text;
mod theme;
mod values;
mod websocket;

pub use values::run as write_start_values;

use crate::journal::Journal;
use crate::supervisor::{Outcome, SHUTDOWN_DEADLINE, StopSignals, Supervisor};
use changes::Changes;
use client::Proxies;
use config::{Config, Start};
use events::Events;
use groups::Group;
use hobnix_core::log::Level;
use host::HostNames;
use listen::Context;
use reads::Reads;
use signin::Signin;
use skeleton::Skeleton;
use std::sync::Arc;
use std::time::Duration;
use streams::Streams;
use tokio::net::TcpListener;

/// The exit code when the web role cannot start (systemd restarts the unit).
const EXIT_FAILED: u8 = 1;

/// How long the runtime waits for blocking work (a connect to the socket) after the tasks ended.
const RUNTIME_DEADLINE: Duration = Duration::from_secs(1);

/// Runs the web role until SIGTERM or SIGINT; gives the exit code.
pub fn run(journal: Journal) -> u8 {
    let Some((config, context)) = prepare(journal) else {
        return EXIT_FAILED;
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            journal.write(
                Level::Error,
                "runtime_failed",
                &[("error", &error.to_string())],
            );
            return EXIT_FAILED;
        }
    };
    let outcome = runtime.block_on(async {
        let signals = match StopSignals::new() {
            Ok(signals) => signals,
            Err(error) => {
                journal.write(
                    Level::Error,
                    "signals_failed",
                    &[("error", &error.to_string())],
                );
                return Outcome::NoSignals;
            }
        };
        let listener = match TcpListener::bind((config.bind, config.port)).await {
            Ok(listener) => listener,
            Err(error) => {
                let address = format!("{}:{}", config.bind, config.port);
                journal.write(
                    Level::Error,
                    "bind_failed",
                    &[("address", &address), ("error", &error.to_string())],
                );
                return Outcome::TaskEnded("listener");
            }
        };
        let mut supervisor = Supervisor::new(journal, SHUTDOWN_DEADLINE);
        let shutdown = supervisor.shutdown_token();
        supervisor.spawn("listener", listen::serve(listener, context, shutdown));
        supervisor.run(signals.recv()).await
    });
    runtime.shutdown_timeout(RUNTIME_DEADLINE);
    outcome.exit_code()
}

/// Reads the environment and the start file and checks the route groups; logs the start line, or why it cannot start.
fn prepare(journal: Journal) -> Option<(Config, Arc<Context>)> {
    let refused = |error: &dyn std::error::Error| {
        journal.write(Level::Error, "refused", &[("error", &error.to_string())]);
    };
    let config = Config::from_vars(|name| std::env::var(name).ok())
        .map_err(|error| refused(&error))
        .ok()?;
    let start = config::read_start(&config.start_file)
        .map_err(|error| refused(&error))
        .ok()?;
    if start == Start::Missing {
        let path = config.start_file.display().to_string();
        journal.write(
            Level::Warn,
            "start_file_missing",
            &[("path", &path), ("values", "empty")],
        );
    }
    let values = start.values();
    let groups = groups::parse(&values.rust_routes)
        .map_err(|error| refused(&error))
        .ok()?;
    let shown = |path: Option<&std::path::Path>| {
        path.map_or_else(|| "-".to_string(), |path| path.display().to_string())
    };
    journal.write(
        Level::Info,
        "start",
        &[
            ("version", hobnix_core::version()),
            ("role", "web"),
            ("address", &format!("{}:{}", config.bind, config.port)),
            ("legacy_socket", &shown(Some(&config.legacy_socket))),
            ("daemon_socket", &shown(Some(&config.daemon_socket))),
            ("root", &shown(config.root.as_deref())),
            ("rust_routes", &groups.names()),
        ],
    );
    let proxies = Proxies {
        is_secure: config.is_secure,
        is_proxy_trusted: config.is_proxy_trusted,
    };
    let context = Context::new(
        proxies,
        HostNames::new(&values),
        journal,
        config.legacy_socket.clone(),
    );
    let context = with_groups(context, &groups, &config, journal);
    Some((config, Arc::new(context)))
}

/// The context with the route groups that Rust serves attached.
fn with_groups(
    context: Context,
    groups: &groups::Groups,
    config: &Config,
    journal: Journal,
) -> Context {
    let context = if groups.contains(Group::Signin) {
        context.with_signin(Signin {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    let context = if groups.contains(Group::Events) {
        context.with_events(Events {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    let context = if groups.contains(Group::Streams) {
        context.with_streams(Streams {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    let context = if groups.contains(Group::Rest) {
        context.with_rest(rest::Rest {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    let context = if groups.contains(Group::Changes) {
        context.with_changes(Changes {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    let context = if groups.contains(Group::Reads) {
        context.with_reads(Reads {
            daemon_socket: config.daemon_socket.clone(),
        })
    } else {
        context
    };
    if !groups.contains(Group::Skeleton) {
        return context;
    }
    let Some(root) = &config.root else {
        // web-serve.py keeps the group: it knows its own frontend folder
        journal.write(
            Level::Warn,
            "skeleton_forwarded",
            &[("why", "HS_WEB_ROOT is not set")],
        );
        return context;
    };
    context.with_skeleton(Skeleton {
        root: root.clone(),
        daemon_socket: config.daemon_socket.clone(),
        away: skeleton::Away::default(),
    })
}
