//! The small routes of the web interface that are left (#1433 step 1): `GET /api/settings-layout` and `GET` and `POST /api/changes/seen` of
//! scripts/web-serve.py. hobnixd checks the cookie (and the CSRF token of the post), then answers from the state folder: the layout of
//! the Settings pages that installed packages brought, and the last revision of the changelog each web user has seen.

use super::auth::Signin;
use crate::journal::Journal;
use hobnix_core::api::socket::{ChangeOutcome, RestRequest, RestRoute};
use hobnix_core::log::Level;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The state folder when `HS_STATE_DIR` is not set.
const STATE_DIR: &str = "/var/lib/hs";
/// The most bytes read of a file of the state folder.
const READ_LIMIT: u64 = 1 << 20;

/// Where the files are.
#[derive(Debug, Clone)]
pub struct RestSettings {
    /// `layout.overlay.json`: which Settings page shows an option of a package.
    layout: PathBuf,
    /// The file of the revisions seen (`HS_WEB_CHANGES_SEEN_FILE`); None keeps them in memory only (set empty).
    changes_seen: Option<PathBuf>,
}

impl RestSettings {
    /// The places from the environment through `var`.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> RestSettings {
        let state = PathBuf::from(
            var("HS_STATE_DIR")
                .filter(|dir| !dir.is_empty())
                .unwrap_or_else(|| STATE_DIR.to_owned()),
        );
        let seen = match var("HS_WEB_CHANGES_SEEN_FILE") {
            Some(path) if path.is_empty() => None,
            Some(path) => Some(PathBuf::from(path)),
            None => Some(state.join("web-changes-seen.json")),
        };
        RestSettings {
            layout: state.join("generated/layout.overlay.json"),
            changes_seen: seen,
        }
    }
}

/// The answers of the small routes.
#[derive(Debug)]
pub struct RestStore {
    settings: RestSettings,
    seen: Mutex<BTreeMap<String, String>>,
    journal: Journal,
}

/// True for 40 lower-case hexadecimal digits: a revision.
fn is_revision(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_json(path: &Path) -> Option<Value> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(READ_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    serde_json::from_str(&text).ok()
}

fn answer(code: u16, body: Value) -> ChangeOutcome {
    ChangeOutcome::Answer { code, body }
}

impl RestStore {
    /// The store for this installation.
    pub fn from_env(journal: Journal) -> RestStore {
        RestStore::new(
            RestSettings::from_vars(|name| std::env::var(name).ok()),
            journal,
        )
    }

    /// The store with the places of `settings`; the revisions seen are read from their file.
    pub fn new(settings: RestSettings, journal: Journal) -> RestStore {
        let seen = settings
            .changes_seen
            .as_deref()
            .and_then(read_json)
            .and_then(|value| match value {
                Value::Object(object) => Some(object),
                Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Array(_) => None,
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(user, rev)| {
                rev.as_str()
                    .filter(|rev| is_revision(rev))
                    .map(|rev| (user, rev.to_owned()))
            })
            .collect();
        RestStore {
            settings,
            seen: Mutex::new(seen),
            journal,
        }
    }

    fn seen(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer to one of the small routes.
    pub fn answer(&self, signin: &Signin, request: &RestRequest) -> ChangeOutcome {
        // a change needs the CSRF token as well; both come before anything else
        let change = matches!(
            request.route,
            RestRoute::ChangesSeenSet { .. } | RestRoute::Unlock { .. }
        );
        let principal = match signin.authenticate(&request.credential, &request.client, change) {
            Ok(principal) => principal,
            Err(refusal) => return ChangeOutcome::Refused { refusal },
        };
        match &request.route {
            RestRoute::SettingsLayout => answer(200, self.layout()),
            RestRoute::ChangesSeen => {
                let rev = self
                    .seen()
                    .get(&principal.user)
                    .cloned()
                    .unwrap_or_default();
                answer(200, json!({ "rev": rev }))
            }
            RestRoute::Unlock { passphrase } => {
                signin.unlock(&principal, passphrase.as_ref(), &request.client)
            }
            RestRoute::ChangesSeenSet { rev } => {
                match rev.as_str().filter(|rev| is_revision(rev)) {
                    Some(rev) => {
                        self.set_seen(&principal.user, rev);
                        self.journal.write(
                            Level::Info,
                            "changes_seen",
                            &[("user", &principal.user)],
                        );
                        answer(200, json!({ "ok": true }))
                    }
                    None => answer(400, json!({ "error": "That revision is not allowed." })),
                }
            }
        }
    }

    /// The layout of the pages of packages; `{}` while there is none or it cannot be read.
    fn layout(&self) -> Value {
        read_json(&self.settings.layout)
            .filter(Value::is_object)
            .unwrap_or_else(|| Value::Object(Map::new()))
    }

    /// Keeps that `user` has seen `rev`, in memory and in the file (0600, written whole and moved into place).
    fn set_seen(&self, user: &str, rev: &str) {
        let mut seen = self.seen();
        seen.insert(user.to_owned(), rev.to_owned());
        let Some(path) = &self.settings.changes_seen else {
            return;
        };
        let temporary = path.with_extension("json.tmp");
        let written = serde_json::to_vec(&*seen)
            .map_err(std::io::Error::from)
            .and_then(|bytes| {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&temporary)?;
                file.write_all(&bytes)?;
                std::fs::rename(&temporary, path)
            });
        if written.is_err() {
            // the revision stays in memory: the page still works, and the next change tries the file again
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod unlock_tests;
