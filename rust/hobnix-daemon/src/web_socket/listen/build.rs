//! What the socket answers, made from the environment of the daemon.

use super::super::Settings;
use super::super::auth::{AuthSettings, Signin};
use super::super::board::Board;
use super::super::changes::ChangeStore;
use super::super::events::{EventHub, HubSettings};
use super::super::facts::Facts;
use super::super::files::Files;
use super::super::live::LiveStore;
use super::super::page::PagePlaces;
use super::super::pair::Pair;
use super::super::reads::{ReadSettings, ReadStore};
use super::super::rest::RestStore;
use super::super::streams::{JobStreams, LogStreams, NetmapStreams};
use super::super::terminal::relay::{Relay, Timing};
use super::super::terminal::{Limits, Tickets};
use super::Exchange;
use crate::journal::Journal;
use hobnix_core::system::{Config, Host};
use std::path::Path;
use std::sync::Arc;

/// What the socket of `settings` answers, from the environment of this program.
pub(super) fn exchange_of(settings: Settings, host: Host, journal: Journal) -> Exchange {
    let config = Config::from_env();
    let reads = ReadStore::new(
        Host::from_config(&config),
        ReadSettings::from_env(),
        settings.page.clone(),
    );
    let change_host = Host::from_config(&config);
    let live_host = Host::from_config(&config);
    let events_host = Host::from_config(&config);
    let signin = Signin::start(
        AuthSettings::from_env(),
        settings.page.clone(),
        config,
        journal,
    );
    // the reads, the changes and the sign-in are one group of `webRustRoutes` for now: no sign-in, no read and no change
    let reads = reads.filter(|_| signin.is_some());
    // a start forgets the kept answers of these reads
    let changes = reads
        .clone()
        .and_then(|kept| ChangeStore::from_env(change_host, kept, journal));
    if let Some(reads) = &reads {
        reads.start_warmer();
    }
    let live = signin
        .is_some()
        .then(|| LiveStore::from_env(live_host, journal));
    // the streams of the event hub clear the kept reads when something outside the web interface changed
    let events = reads.clone().map(|kept| {
        let hub = EventHub::new(
            HubSettings {
                state_db: settings.state_db.clone(),
                settings_dir: settings.page.settings.clone(),
            },
            Box::new(move || kept.clear()),
        );
        hub.start(events_host);
        hub
    });
    let (jobs, logs, netmap) = follow_streams(signin.is_some());
    let terminal = signin
        .is_some()
        .then(|| terminal_of(&settings.passwd, journal));
    let small = small_routes(signin.is_some(), journal, reads.as_ref(), &settings.page);
    let facts = Facts::new(settings.state_db, settings.facts_ttl, host);
    small.attach(
        Exchange::new(settings.page, facts)
            .with_signin(signin)
            .with_reads(reads)
            .with_changes(changes)
            .with_live(live)
            .with_events(events)
            .with_jobs(jobs)
            .with_logs(logs)
            .with_netmap(netmap)
            .with_terminal(terminal),
    )
}

/// The ticket book of the browser terminal and the relay that opens the terminals its tickets are for.
fn terminal_of(passwd: &Path, journal: Journal) -> (Arc<Tickets>, Relay) {
    let config = Config::from_env();
    let tickets = Arc::new(Tickets::new(Host::from_config(&config), Limits::TERMINAL));
    let relay = Relay::new(
        Arc::clone(&tickets),
        Host::from_config(&config),
        passwd.to_path_buf(),
        journal,
        Timing::SERVER,
    );
    (tickets, relay)
}

/// The stores of the small routes.
struct Small {
    rest: Option<RestStore>,
    pair: Option<Pair>,
    board: Option<Board>,
    files: Option<Files>,
}

impl Small {
    /// `exchange` answering them.
    fn attach(self, exchange: Exchange) -> Exchange {
        exchange
            .with_rest(self.rest)
            .with_pair(self.pair)
            .with_board(self.board)
            .with_files(self.files)
    }
}

/// The store of the small routes, the door of the code pairing, the dashboard and the files; all need the sign-in group, the dashboard
/// the reads too.
fn small_routes(
    signed_in: bool,
    journal: Journal,
    reads: Option<&ReadStore>,
    page: &PagePlaces,
) -> Small {
    Small {
        rest: signed_in.then(|| RestStore::from_env(journal)),
        pair: signed_in.then(|| Pair::new(Host::from_config(&Config::from_env()))),
        board: reads
            .filter(|_| signed_in)
            .map(|kept| Board::from_env(kept.clone(), page.clone())),
        files: signed_in
            .then(|| Files::from_env(page.clone(), Host::from_config(&Config::from_env()))),
    }
}

/// The streams that follow a job, a log and the network map; they take the same sign-in as the reads.
fn follow_streams(
    signed_in: bool,
) -> (
    Option<JobStreams>,
    Option<LogStreams>,
    Option<NetmapStreams>,
) {
    let config = Config::from_env();
    (
        signed_in.then(|| JobStreams::new(Host::from_config(&config))),
        signed_in.then(|| LogStreams::new(Host::from_config(&config))),
        signed_in.then(|| NetmapStreams::new(Host::from_config(&config))),
    )
}
