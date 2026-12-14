//! What the environment says to the live collector (hobnix/core#1341 step 5d): the files and the numbers `HS_LIVE_*` set in
//! `scripts/live-collect.py`. A value that is no number, or out of its range, is the default, as there.

use super::rules::Pacing;
use crate::system::Config;
use std::path::PathBuf;
use std::time::Duration;

const DEFAULT_STATE_DIR: &str = "/var/lib/hs";
const DEFAULT_LOCKED_MARKER: &str = "/run/hs/storage-locked";

/// The files and numbers of the collector.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The state database (`HS_STATE_DB`, else `state.db` of `HS_STATE_DIR`).
    pub database: PathBuf,
    /// While this file exists the storage is locked (`HS_LOCKED_MARKER`).
    pub locked_marker: PathBuf,
    /// The topic table (`HS_LIVE_TOPICS`, else lib/live-topics.tsv of the scripts folder).
    pub topics_file: PathBuf,
    /// The slow reads (`HS_COLLECTED_FILE`, else lib/collected-reads.tsv of the scripts folder).
    pub collected_file: PathBuf,
    /// The named events (`HS_EVENT_TOPICS`, else lib/event-topics.tsv of the scripts folder).
    pub event_topics_file: PathBuf,
    /// Where the numbers of the load are written for `hs live load` (`HS_LIVE_LOAD_FILE`, else live-load.json of `HS_RUN_DIR`).
    pub load_file: PathBuf,
    /// The datagram socket of the web server, poked after a counter (`HS_LIVE_SOCK`, else live.sock of `HS_RUN_DIR`).
    pub web_socket: PathBuf,
    /// Reads at once (`HS_LIVE_PARALLEL`, 4).
    pub parallel: usize,
    /// Seconds between two heartbeats (`HS_LIVE_BEAT`, 5).
    pub beat_every: Duration,
    /// Seconds between two looks at the change counters (`HS_LIVE_WATCH`, 1).
    pub watch_every: Duration,
    /// The look-back of the load numbers (`HS_LIVE_WINDOW`, 60 s).
    pub window: Duration,
    /// Gaps, duty and budget of the reads.
    pub pacing: Pacing,
}

impl Settings {
    /// The settings of `config`. The scripts folder names the two tables unless the environment does.
    pub fn from_config(config: &Config) -> Settings {
        let path = |name: &str| config.filled(name).map(PathBuf::from);
        let state_dir = path("HS_STATE_DIR").unwrap_or_else(|| PathBuf::from(DEFAULT_STATE_DIR));
        let in_scripts = |file: &str| {
            config.scripts_folder().map_or_else(
                || PathBuf::from(file),
                |folder| PathBuf::from(format!("{folder}/lib/{file}")),
            )
        };
        let float = |name: &str, default: f64, low: f64, strict: bool| {
            let value = config
                .filled(name)
                .and_then(|text| text.parse::<f64>().ok());
            value
                .filter(|n| n.is_finite() && if strict { *n > low } else { *n >= low })
                .unwrap_or(default)
        };
        let defaults = Pacing::default();
        Settings {
            database: path("HS_STATE_DB").unwrap_or_else(|| state_dir.join("state.db")),
            locked_marker: path("HS_LOCKED_MARKER")
                .unwrap_or_else(|| PathBuf::from(DEFAULT_LOCKED_MARKER)),
            topics_file: path("HS_LIVE_TOPICS").unwrap_or_else(|| in_scripts("live-topics.tsv")),
            collected_file: path("HS_COLLECTED_FILE")
                .unwrap_or_else(|| in_scripts("collected-reads.tsv")),
            event_topics_file: path("HS_EVENT_TOPICS")
                .unwrap_or_else(|| in_scripts("event-topics.tsv")),
            load_file: path("HS_LIVE_LOAD_FILE").unwrap_or_else(|| {
                path("HS_RUN_DIR")
                    .unwrap_or_else(|| PathBuf::from("/run/hs"))
                    .join("live-load.json")
            }),
            web_socket: path("HS_LIVE_SOCK").unwrap_or_else(|| {
                path("HS_RUN_DIR")
                    .unwrap_or_else(|| PathBuf::from("/run/hs"))
                    .join("live.sock")
            }),
            parallel: config
                .filled("HS_LIVE_PARALLEL")
                .and_then(|text| text.parse::<usize>().ok())
                .filter(|n| *n >= 1)
                .unwrap_or(4),
            beat_every: Duration::from_secs(
                config
                    .filled("HS_LIVE_BEAT")
                    .and_then(|text| text.parse::<u64>().ok())
                    .map_or(5, |n| n.max(1)),
            ),
            watch_every: Duration::from_secs_f64(float("HS_LIVE_WATCH", 1.0, 0.0, true)),
            window: Duration::from_secs_f64(float("HS_LIVE_WINDOW", 60.0, 1.0, false)),
            pacing: Pacing {
                duty: float("HS_LIVE_DUTY", defaults.duty, 0.0, false),
                budget: float("HS_LIVE_BUDGET", defaults.budget, 0.01, false),
                min_gap: float("HS_LIVE_MIN_GAP", defaults.min_gap, 0.0, false),
                any_gap: float("HS_LIVE_ANY_GAP", defaults.any_gap, 0.0, false),
            },
        }
    }
}

#[cfg(test)]
mod tests;
