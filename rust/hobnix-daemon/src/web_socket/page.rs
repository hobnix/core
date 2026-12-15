//! `page`: the values the pages need before sign-in, as `_hello_static` and `Config` of scripts/web-serve.py read them. Nothing here
//! needs the locked storage (ADR 0037 rule 11): runtime settings, the lock marker, the first-run file and the unit's environment.

use hobnix_core::api::socket::{Domain, PageValues};
use serde_json::Value;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `DEFAULT_ACCENT` of web-serve.py.
pub(super) const DEFAULT_ACCENT: &str = "#9184d9";

/// The lock marker when `HS_LOCKED_MARKER` is not set.
const LOCKED_MARKER: &str = "/run/hs/storage-locked";

/// The local account when `HS_WEB_LOCAL_USER` is not set.
const LOCAL_USER: &str = "adminuser";

/// Wrong tokens before a first-run token is burned (`MAX_FAILS` of `scripts/first_run.py`).
const FIRST_RUN_MAX_FAILS: f64 = 5.0;

/// The most of a settings file or the first-run file that is read.
const READ_LIMIT: u64 = 1 << 20;

/// Where the values of `page` come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagePlaces {
    /// `/var/lib/hs/settings` (`HS_SETTINGS_DIR`, else `settings` in the state folder).
    pub settings: PathBuf,
    /// The marker of the locked storage (`HS_LOCKED_MARKER`).
    pub locked_marker: PathBuf,
    /// The first-run file (`HS_FIRST_RUN_FILE`, else `first-run.json` in the state folder); None when it is set empty: no setup.
    pub first_run: Option<PathBuf>,
    /// The domain's `NetBIOS` name (`HS_WEB_WORKGROUP`); empty: no domain.
    pub workgroup: String,
    /// The domain's DNS name (`HS_WEB_REALM`).
    pub realm: String,
    /// The local account (`HS_WEB_LOCAL_USER`).
    pub local_user: String,
    /// The accent when the setting is empty (`HS_WEB_ACCENT`, else `DEFAULT_ACCENT` of web-serve.py, `#9184d9`).
    pub accent: String,
    /// The terminal when there is no setting (`HS_WEB_TERMINAL` = `1`).
    pub terminal: bool,
    /// How long a terminal may stay without typing when there is no setting (`HS_WEB_TERM_IDLE_MINUTES`, 30 minutes).
    pub terminal_idle: Duration,
    /// How long a terminal may stay open when there is no setting (`HS_WEB_TERM_MAX_HOURS`, 8 hours).
    pub terminal_max: Duration,
}

impl PagePlaces {
    /// The places from the environment through `var`; `state` is the state folder.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>, state: &Path) -> PagePlaces {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let first_run = match var("HS_FIRST_RUN_FILE") {
            Some(path) if path.is_empty() => None,
            Some(path) => Some(PathBuf::from(path)),
            None => Some(state.join("first-run.json")),
        };
        PagePlaces {
            settings: set("HS_SETTINGS_DIR").map_or_else(|| state.join("settings"), PathBuf::from),
            locked_marker: PathBuf::from(
                set("HS_LOCKED_MARKER").unwrap_or_else(|| LOCKED_MARKER.to_string()),
            ),
            first_run,
            workgroup: var("HS_WEB_WORKGROUP").unwrap_or_default(),
            realm: var("HS_WEB_REALM").unwrap_or_default(),
            local_user: var("HS_WEB_LOCAL_USER").unwrap_or_else(|| LOCAL_USER.to_string()),
            accent: set("HS_WEB_ACCENT").unwrap_or_else(|| DEFAULT_ACCENT.to_string()),
            terminal: var("HS_WEB_TERMINAL").is_some_and(|value| value == "1"),
            terminal_idle: span(var("HS_WEB_TERM_IDLE_MINUTES"), 60).unwrap_or(THIRTY_MINUTES),
            terminal_max: span(var("HS_WEB_TERM_MAX_HOURS"), 3600).unwrap_or(EIGHT_HOURS),
        }
    }

    /// Whether the storage is locked (the marker exists).
    pub fn is_locked(&self) -> bool {
        self.locked_marker.exists()
    }

    /// How long a terminal may stay without typing and how long it may stay open (`webTerminalIdleMinutes`, `webTerminalMaxHours`).
    pub fn terminal_times(&self) -> (Duration, Duration) {
        let setting = |key: &str, unit: u64| span(runtime_setting(&self.settings, key), unit);
        (
            setting("webTerminalIdleMinutes", 60).unwrap_or(self.terminal_idle),
            setting("webTerminalMaxHours", 3600).unwrap_or(self.terminal_max),
        )
    }

    /// Whether the browser terminal is on (setting `webTerminal`, else `HS_WEB_TERMINAL`).
    pub fn terminal_on(&self) -> bool {
        runtime_setting(&self.settings, "webTerminal")
            .map_or(self.terminal, |value| value == "true")
    }

    /// The values of `page` now.
    pub fn values(&self) -> PageValues {
        let locked = self.is_locked();
        let accent = runtime_setting(&self.settings, "webAccent")
            .filter(|accent| !accent.is_empty())
            .unwrap_or_else(|| self.accent.clone());
        let terminal = self.terminal_on();
        let domain = (!self.workgroup.is_empty()).then(|| Domain {
            available: !locked,
            workgroup: self.workgroup.clone(),
            realm: self.realm.clone(),
        });
        PageValues {
            accent,
            terminal,
            locked,
            domain,
            local_user: self.local_user.clone(),
            setup_open: self
                .first_run
                .as_deref()
                .is_some_and(|path| first_run_open(path, now_seconds())),
        }
    }
}

/// The text of a file, at most [`READ_LIMIT`] bytes; None when it cannot be read.
pub(crate) fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(READ_LIMIT).read_to_end(&mut bytes))
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A runtime setting as `runtime_setting` of `scripts/hs_ext.py` reads it: the first line without the white space around it; None when
/// there is no file.
/// A time of `unit` seconds times the number above zero that the text holds; None for anything else.
fn span(text: Option<String>, unit: u64) -> Option<Duration> {
    let number = text?.trim().parse::<f64>().ok()?;
    let seconds = number * f64::from(u32::try_from(unit).ok()?);
    (number > 0.0)
        .then(|| Duration::try_from_secs_f64(seconds).ok())
        .flatten()
}

/// The idle time and the age of a terminal when nothing says another.
const THIRTY_MINUTES: Duration = Duration::from_mins(30);
const EIGHT_HOURS: Duration = Duration::from_hours(8);

pub(crate) fn runtime_setting(settings: &Path, key: &str) -> Option<String> {
    let text = read_text(&settings.join(key))?;
    Some(
        text.split('\n')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string(),
    )
}

/// Seconds since 1970, as `time.time()`.
pub(crate) fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// `FirstRun.is_open` of `scripts/first_run.py`: a token is pending, not burned and not expired at `now`. Only the answer leaves here.
fn first_run_open(path: &Path, now: f64) -> bool {
    let Some(Value::Object(flag)) =
        read_text(path).and_then(|text| serde_json::from_str(&text).ok())
    else {
        return false;
    };
    let number = |key: &str| flag.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    // int(expires - now) > 0 in Python: at least one whole second left
    flag.get("state").and_then(Value::as_str) == Some("pending")
        && number("fails") < FIRST_RUN_MAX_FAILS
        && (number("expires") - now).trunc() > 0.0
}

/// `FirstRun.wizard() == "open"` of `scripts/first_run.py`: the setup is done and the first-run web wizard is still to be shown. A done
/// record without the field (a server set up before the wizard existed) counts as done.
pub(crate) fn first_run_wizard_open(path: &Path) -> bool {
    let Some(Value::Object(flag)) =
        read_text(path).and_then(|text| serde_json::from_str(&text).ok())
    else {
        return false;
    };
    flag.get("state").and_then(Value::as_str) == Some("done")
        && flag.get("wizard").and_then(Value::as_str) == Some("open")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(state: &Path, extra: &[(&str, &str)]) -> PagePlaces {
        let vars: Vec<(String, String)> = extra
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        PagePlaces::from_vars(
            |name| {
                vars.iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            },
            state,
        )
    }

    #[test]
    fn the_defaults_are_those_of_web_serve() {
        let found = places(Path::new("/var/lib/hs"), &[]);
        assert_eq!(found.settings, Path::new("/var/lib/hs/settings"));
        assert_eq!(found.locked_marker, Path::new(LOCKED_MARKER));
        assert_eq!(
            found.first_run.as_deref(),
            Some(Path::new("/var/lib/hs/first-run.json"))
        );
        assert_eq!(found.local_user, "adminuser");
        assert_eq!(found.accent, DEFAULT_ACCENT);
        assert!(!found.terminal);
        assert_eq!(
            places(Path::new("/s"), &[("HS_FIRST_RUN_FILE", "")]).first_run,
            None
        );
    }

    #[test]
    fn the_first_run_is_open_only_while_a_token_is_pending() {
        let dir = std::env::temp_dir().join(format!("hobnix-first-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("first-run.json");
        let cases = [
            (r#"{"state": "pending", "expires": 1100, "fails": 0}"#, true),
            (
                r#"{"state": "pending", "expires": 1000.5, "fails": 0}"#,
                false,
            ),
            (
                r#"{"state": "pending", "expires": 1100, "fails": 5}"#,
                false,
            ),
            (r#"{"state": "pending", "expires": 1100}"#, true),
            (r#"{"state": "done", "expires": 1100}"#, false),
            (r#"{"state": "other"}"#, false),
            ("[]", false),
            ("not json", false),
        ];
        for (text, open) in cases {
            std::fs::write(&path, text).expect("write");
            assert_eq!(first_run_open(&path, 1000.0), open, "{text}");
        }
        std::fs::remove_dir_all(&dir).unwrap_or_default();
        assert!(!first_run_open(&path, 1000.0));
    }
}
