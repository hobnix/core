//! `hobnix event-emit <source>.<kind> <subject> [text] [--level L] [--payload JSON]`: the words, exit codes and environment of
//! `state-db.py emit`, answered by hobnix-core. Not in use: the writer of the event log is state-db.py (hobnix/core#1336).
//!
//! Exit codes follow state-db.py: 0 written, 1 refused or database error (a missing database too), 2 usage.

use crate::output;
use hobnix_core::db::StateDb;
use hobnix_core::db::history::HistoryDb;
use hobnix_core::db::history_store::{EventStore, event_store};
use hobnix_core::events::{self, EmitRequest, EventName, KindFiles, Level, Retention};
use hobnix_core::system::socket;
use hobnix_core::{EXIT_OK, Error, Result};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const EXIT_USAGE: u8 = 2;
const USAGE: &str = "usage: emit <source>.<kind> <subject> [text] [--level info|warn|error] [--payload JSON]  (a kind is <source>.<kind>, lower case)";
const BAD_LEVEL: &str = "level is info, warn or error";

/// The request in the words, or the usage line to print. As in state-db.py, an option without a value is an ordinary word, the last of
/// a repeated option counts and words after the text are ignored.
fn parse(args: &[String]) -> std::result::Result<EmitRequest, &'static str> {
    let (mut words, mut level, mut payload) = (Vec::new(), None, None);
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        let option = match word.as_str() {
            "--level" => &mut level,
            "--payload" => &mut payload,
            _ => {
                words.push(word);
                continue;
            }
        };
        match rest.next() {
            Some(value) => *option = Some(value.clone()),
            None => words.push(word),
        }
    }
    let name = words
        .first()
        .and_then(|w| EventName::parse(w))
        .ok_or(USAGE)?;
    let level = match level {
        Some(text) => Some(Level::parse(&text).ok_or(BAD_LEVEL)?),
        None => None,
    };
    let word = |at: usize| words.get(at).map_or_else(String::new, |w| (*w).clone());
    Ok(EmitRequest {
        name,
        subject: word(1),
        text: word(2),
        level,
        payload,
    })
}

/// The environment of state-db.py, read here only.
struct Environment<F>(F);

impl<F: Fn(&str) -> Option<OsString>> Environment<F> {
    /// A variable that is set and not empty.
    fn filled(&self, name: &str) -> Option<PathBuf> {
        (self.0)(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    fn state_dir(&self) -> PathBuf {
        (self.0)("HS_STATE_DIR").map_or_else(|| PathBuf::from("/var/lib/hs"), PathBuf::from)
    }

    fn settings_dir(&self) -> PathBuf {
        self.filled("HS_SETTINGS_DIR")
            .unwrap_or_else(|| self.state_dir().join("settings"))
    }

    fn history_database(&self) -> PathBuf {
        self.filled("HS_HISTORY_DB")
            .unwrap_or_else(|| self.state_dir().join("history.db"))
    }

    fn database(&self) -> PathBuf {
        (self.0)("HS_STATE_DB").map_or_else(|| self.state_dir().join("state.db"), PathBuf::from)
    }

    /// The scripts: `HS_SCRIPTS` as `hs` exports it, else where a server has them.
    fn kind_files(&self) -> KindFiles {
        let installed = self.filled("HS_PKG_EVENTS_DIR").unwrap_or_else(|| {
            self.filled("HS_STATE_DIR")
                .unwrap_or_else(|| PathBuf::from("/var/lib/hs"))
                .join("pkg-events")
        });
        KindFiles {
            scripts: self
                .filled("HS_SCRIPTS")
                .unwrap_or_else(|| PathBuf::from("/etc/nixos/scripts")),
            installed,
        }
    }

    fn socket(&self) -> PathBuf {
        self.filled("HS_LIVE_SOCK").unwrap_or_else(|| {
            self.filled("HS_RUN_DIR")
                .unwrap_or_else(|| PathBuf::from("/run/hs"))
                .join("live.sock")
        })
    }

    /// A whole number; `unset` when the variable is not there. Set to anything else it is an error, as for python's `int()`.
    fn number(&self, name: &str, unset: i64) -> Result<i64> {
        let Some(value) = (self.0)(name) else {
            return Ok(unset);
        };
        value
            .to_str()
            .and_then(|text| text.trim().parse().ok())
            .ok_or_else(|| Error::failed(format!("{name} is not a whole number")))
    }

    fn retention(&self) -> Result<Retention> {
        let standard = Retention::default();
        Ok(Retention {
            keep: self.number("HS_EVENT_KEEP", standard.keep)?,
            days: self.number("HS_EVENT_DAYS", standard.days)?,
            ephemeral_days: self.number("HS_EVENT_EPHEMERAL_DAYS", standard.ephemeral_days)?,
            metric_days: self.number("HS_EVENT_METRIC_DAYS", standard.metric_days)?,
        })
    }

    /// `HS_NOW` (tests), when it is set and not empty, else the clock.
    fn now(&self) -> Result<i64> {
        if self.filled("HS_NOW").is_some() {
            return self.number("HS_NOW", 0);
        }
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_secs()).ok())
            .ok_or_else(|| Error::failed("the clock is before 1970"))
    }
}

fn write(request: &EmitRequest) -> Result<()> {
    let environment = Environment(|name: &str| std::env::var_os(name));
    write_in(&environment, request)?;
    // best effort: whether anybody listens does not change the result
    socket::poke(&environment.socket());
    Ok(())
}

/// The file is the one the setting `historyStore` names (ADR 0042); a value that is neither `state` nor `history` is an error, never a guess.
fn write_in<F: Fn(&str) -> Option<OsString>>(
    environment: &Environment<F>,
    request: &EmitRequest,
) -> Result<()> {
    let now = environment.now()?;
    match event_store(&environment.settings_dir())? {
        EventStore::State => {
            let retention = environment.retention()?;
            let mut db = StateDb::open_rw(&environment.database())?;
            events::emit(&mut db, now, request, retention, &environment.kind_files())
        }
        EventStore::History => {
            let mut db = HistoryDb::open_existing(&environment.history_database())?;
            events::emit_history(&mut db, now, request, &environment.kind_files())
        }
    }
}

pub(crate) fn run(args: &[String]) -> Result<u8> {
    let request = match parse(args) {
        Ok(request) => request,
        Err(usage) => {
            let written = output::error_line(format_args!("hobnix: {usage}"));
            return Ok(output::exit_with(written, EXIT_USAGE));
        }
    };
    match write(&request) {
        Ok(()) => Ok(EXIT_OK),
        // a missing database is exit 1 here, not the 2 of other commands: 2 means usage
        Err(Error::Missing(reason)) => Err(Error::Failed(reason)),
        Err(other) => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn options_may_stand_anywhere_and_the_last_one_counts() {
        let request = parse(&words(&[
            "--level",
            "info",
            "a.b",
            "s",
            "--payload",
            "{}",
            "t",
            "more",
            "--level",
            "warn",
        ]))
        .expect("request");
        assert_eq!(
            (request.subject.as_str(), request.text.as_str()),
            ("s", "t")
        );
        assert_eq!(request.level, Some(Level::Warn));
        assert_eq!(request.payload.as_deref(), Some("{}"));
    }

    #[test]
    fn an_option_without_a_value_is_a_word() {
        let request = parse(&words(&["a.b", "--level"])).expect("request");
        assert_eq!(request.subject, "--level");
        assert_eq!(request.level, None);
    }

    #[test]
    fn a_bad_kind_or_level_is_a_usage_error() {
        assert_eq!(parse(&[]), Err(USAGE));
        assert_eq!(parse(&words(&["storage"])), Err(USAGE));
        assert_eq!(parse(&words(&["a.b", "--level", "loud"])), Err(BAD_LEVEL));
    }

    fn environment(set: &'static [(&str, &str)]) -> Environment<impl Fn(&str) -> Option<OsString>> {
        Environment(move |name: &str| {
            set.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        })
    }

    #[test]
    fn the_defaults_are_those_of_the_server() {
        let unset = environment(&[]);
        assert_eq!(unset.database(), PathBuf::from("/var/lib/hs/state.db"));
        assert_eq!(unset.socket(), PathBuf::from("/run/hs/live.sock"));
        assert_eq!(
            unset.kind_files().installed,
            PathBuf::from("/var/lib/hs/pkg-events")
        );
        assert!(matches!(unset.retention(), Ok(retention) if retention == Retention::default()));
    }

    #[test]
    fn a_number_that_is_none_is_an_error() {
        assert!(environment(&[("HS_EVENT_KEEP", "")]).retention().is_err());
        assert!(
            environment(&[("HS_EVENT_DAYS", "ten")])
                .retention()
                .is_err()
        );
        assert!(matches!(environment(&[("HS_NOW", " 5 ")]).now(), Ok(5)));
    }

    fn request() -> EmitRequest {
        EmitRequest {
            name: EventName::parse("storage.new").expect("kind"),
            subject: String::new(),
            text: String::new(),
            level: None,
            payload: None,
        }
    }

    /// An environment with `HS_STATE_DIR` in a fresh folder and the setting `historyStore` written as `value`.
    fn with_setting(name: &str, value: &str) -> (PathBuf, impl Fn(&str) -> Option<OsString>) {
        let dir = std::env::temp_dir().join(format!("hobnix-cli-{name}-{}", std::process::id()));
        let settings = dir.join("settings");
        std::fs::create_dir_all(&settings).expect("dir");
        std::fs::write(settings.join("historyStore"), value).expect("setting");
        let state = dir.clone();
        (dir, move |key: &str| {
            (key == "HS_STATE_DIR").then(|| state.clone().into_os_string())
        })
    }

    #[test]
    fn the_setting_history_without_a_history_database_is_missing_and_makes_none() {
        let (dir, lookup) = with_setting("history-none", "history\n");
        let result = write_in(&Environment(lookup), &request());
        assert!(matches!(result, Err(Error::Missing(_))), "{result:?}");
        assert!(!dir.join("history.db").exists());
        assert!(!dir.join("state.db").exists());
        std::fs::remove_dir_all(dir).expect("clean");
    }

    #[test]
    fn a_setting_that_is_neither_value_is_refused_and_nothing_is_written() {
        let (dir, lookup) = with_setting("history-bad", "both\n");
        let result = write_in(&Environment(lookup), &request());
        assert!(matches!(result, Err(Error::Refused(_))), "{result:?}");
        assert!(!dir.join("history.db").exists());
        std::fs::remove_dir_all(dir).expect("clean");
    }
}
