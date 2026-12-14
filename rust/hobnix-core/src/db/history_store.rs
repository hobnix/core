//! Which file holds the event log: the runtime setting `historyStore` (config/schema.toml, one file in the settings directory).
//! The one rule that every reader and writer of events asks, so that two programs never disagree (ADR 0042 item 4). Nothing calls it yet.

use crate::system::Config;
use crate::{Error, Result};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The name of the setting file.
const KEY: &str = "historyStore";

/// Where events are written and read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventStore {
    /// `state.db`, as before. The default, and what a missing setting means.
    State,
    /// `history.db`.
    History,
}

/// The store the setting names, read from the file `historyStore` in `settings_dir`. No file, or an empty one, is the default.
///
/// # Errors
/// `Refused` for a value that is neither `state` nor `history`: the events must not go to a file by a guess. `Failed` when the file cannot
/// be read for another reason than being absent.
pub fn event_store(settings_dir: &Path) -> Result<EventStore> {
    let text = match std::fs::read_to_string(settings_dir.join(KEY)) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(EventStore::State),
        Err(error) => {
            return Err(Error::failed(format!("setting {KEY}: {error}")).because(error));
        }
    };
    match text.lines().next().map_or("", str::trim) {
        "" | "state" => Ok(EventStore::State),
        "history" => Ok(EventStore::History),
        other => Err(Error::refused(format!(
            "setting {KEY} is \"{other}\": it must be \"state\" or \"history\""
        ))),
    }
}

/// Where the files of the event log are, with the names of the environment of the scripts (`HS_STATE_DIR`, `HS_STATE_DB`,
/// `HS_HISTORY_DB`, `HS_SETTINGS_DIR`) and the defaults of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPaths {
    /// The folder of the runtime settings.
    pub settings_dir: PathBuf,
    /// `state.db`.
    pub state_db: PathBuf,
    /// `history.db`.
    pub history_db: PathBuf,
    /// The job records (`HS_JOBS_DIR`).
    pub jobs_dir: PathBuf,
}

impl HistoryPaths {
    /// The paths the environment names.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let path = |name: &str| config.filled(name).map(PathBuf::from);
        let state_dir = path("HS_STATE_DIR").unwrap_or_else(|| PathBuf::from("/var/lib/hs"));
        Self {
            settings_dir: path("HS_SETTINGS_DIR").unwrap_or_else(|| state_dir.join("settings")),
            state_db: path("HS_STATE_DB").unwrap_or_else(|| state_dir.join("state.db")),
            history_db: path("HS_HISTORY_DB").unwrap_or_else(|| state_dir.join("history.db")),
            jobs_dir: config.jobs_folder(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    fn store_for(name: &str, content: Option<&str>) -> Result<EventStore> {
        let dir = TempDir::new(name);
        if let Some(content) = content {
            std::fs::write(dir.0.join(KEY), content).unwrap();
        }
        event_store(&dir.0)
    }

    #[test]
    fn no_setting_is_the_state_database() {
        assert_eq!(store_for("store-none", None).unwrap(), EventStore::State);
        assert_eq!(
            store_for("store-empty", Some("\n")).unwrap(),
            EventStore::State
        );
    }

    #[test]
    fn the_two_values_are_read_with_their_line_end() {
        assert_eq!(
            store_for("store-state", Some("state\n")).unwrap(),
            EventStore::State
        );
        assert_eq!(
            store_for("store-history", Some("history\n")).unwrap(),
            EventStore::History
        );
    }

    #[test]
    fn any_other_value_is_refused_and_not_guessed() {
        for text in ["History", "both", "state.db"] {
            assert!(
                matches!(store_for("store-bad", Some(text)), Err(Error::Refused(_))),
                "{text}"
            );
        }
    }

    #[test]
    fn a_directory_instead_of_a_file_fails() {
        let dir = TempDir::new("store-dir");
        std::fs::create_dir(dir.0.join(KEY)).unwrap();
        assert!(matches!(event_store(&dir.0), Err(Error::Failed(_))));
    }
}
