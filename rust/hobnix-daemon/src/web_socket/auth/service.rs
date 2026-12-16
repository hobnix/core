//! The sessions of hobnixd (web-serve.py `Sessions`): kept by the sha256 of their token, written to `sessions.json` on every change
//! and at most every 60 s for `seen` alone. A domain session has the role its person has now, read at most once an hour.

use super::bearer::TokenRows;
use super::domain::{DomainResolver, Groups};
use super::{AuthSettings, password, session_file};
use crate::journal::Journal;
use crate::web_socket::page::{PagePlaces, now_seconds, read_text, runtime_setting};
use hobnix_core::auth::{
    OwnerRoleCache, Role, RoleTable, SessionRecord, SessionToken, Throttle, TokenLimiter,
    session_hash,
};
use hobnix_core::system::{Config, Host};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How often a session whose `seen` alone moved is written.
const SEEN_WRITE: f64 = 60.0;

/// The sessions and the counters of failed tries; behind one lock.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The sessions by the sha256 of their token.
    pub(super) sessions: HashMap<String, SessionRecord>,
    /// When the file was last written.
    saved_at: f64,
    /// The failed sign-ins by key (`ip:`, `user:`, `setup-ip:`, `setup`, `tok:`).
    pub(super) throttle: Throttle,
    /// The failures of each token id (D4).
    pub(super) limiter: TokenLimiter,
}

/// The sign-in side of hobnixd.
#[derive(Debug)]
pub struct Signin {
    pub(super) settings: AuthSettings,
    pub(super) page: PagePlaces,
    pub(super) config: Config,
    pub(super) host: Host,
    pub(super) journal: Journal,
    state: Mutex<State>,
    roles: Mutex<OwnerRoleCache>,
    /// The least role of every `hs sys` row, read once at the start.
    pub(super) table: RoleTable,
    /// The rows of the token file, read again when it changed.
    pub(super) tokens: Mutex<TokenRows>,
    /// Held while an unlock runs: one at a time.
    pub(super) unlocking: Mutex<()>,
}

impl Signin {
    /// The sign-in when `signin` is in the setting `webRustRoutes` (read once, here); None otherwise, and then the session file is
    /// never written. The sessions of the file are loaded.
    pub fn start(
        settings: AuthSettings,
        page: PagePlaces,
        config: Config,
        journal: Journal,
    ) -> Option<Signin> {
        let routes = runtime_setting(&page.settings, "webRustRoutes").unwrap_or_default();
        if !routes.split(',').any(|group| group == "signin") {
            return None;
        }
        let sessions = settings
            .session_file
            .as_deref()
            .map(session_file::load)
            .unwrap_or_default();
        let table = settings
            .roles_file
            .as_deref()
            .and_then(read_text)
            .map(|text| RoleTable::parse(&text))
            .unwrap_or_default();
        let token_file = settings
            .token_file
            .clone()
            .unwrap_or_else(|| config.token_file_path());
        Some(Signin {
            table,
            tokens: Mutex::new(TokenRows::new(token_file)),
            unlocking: Mutex::new(()),
            settings,
            page,
            host: Host::from_config(&config),
            config,
            journal,
            state: Mutex::new(State {
                sessions,
                ..State::default()
            }),
            roles: Mutex::new(OwnerRoleCache::new()),
        })
    }

    /// The state; a poisoned lock is taken over (the maps are whole between two statements).
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the sessions now; a failed write leaves the old file.
    pub(super) fn save(&self, state: &mut State, now: f64) {
        state.saved_at = now;
        if let Some(path) = self.settings.session_file.as_deref() {
            session_file::save(path, &state.sessions, now, &self.settings);
        }
    }

    /// The local account the shell of a terminal runs as.
    pub fn local_user(&self) -> &str {
        &self.page.local_user
    }

    /// How long a terminal may stay without typing, and how long it may stay open.
    pub fn terminal_times(&self) -> (Duration, Duration) {
        self.page.terminal_times()
    }

    /// Whether the session of `token` is still good at `now`, without moving its `seen` on: an open terminal must not keep a session
    /// alive (`_term_alive` of web-serve.py).
    pub fn session_alive(&self, token: &str, now: f64) -> bool {
        let key = session_hash(token);
        let locked = self.locked();
        let state = self.state();
        let Some(record) = state.sessions.get(&key) else {
            return false;
        };
        let fp_changed = record.realm == "local"
            && record.fp.as_deref().is_some_and(|fp| {
                let now_fp = password::fingerprint(&self.settings, &record.user);
                !now_fp.is_empty() && now_fp != fp
            });
        !fp_changed && record.is_live(now, self.settings.idle, self.settings.max_age, locked)
    }

    /// Whether the browser terminal is switched on.
    pub fn terminal_on(&self) -> bool {
        self.page.terminal_on()
    }

    /// Whether the storage is locked.
    pub fn storage_locked(&self) -> bool {
        self.locked()
    }

    /// Whether the storage is locked.
    pub(super) fn locked(&self) -> bool {
        self.page.is_locked()
    }

    /// The groups of the three roles now (the settings `webAppManagerGroup`, `webViewerGroup` win over the unit's values).
    pub(super) fn groups(&self) -> Groups {
        let setting = |key: &str, fallback: &str| {
            runtime_setting(&self.page.settings, key)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| fallback.to_owned())
        };
        Groups {
            admin: self.settings.admin_group.clone(),
            manager: setting("webAppManagerGroup", &self.settings.manager_group),
            viewer: setting("webViewerGroup", &self.settings.viewer_group),
        }
    }

    /// Waits the fail delay plus `extra` seconds; the exchange runs on the blocking pool, so only this connection waits.
    pub(super) fn fail_wait(&self, extra: f64) {
        let seconds = self.settings.fail_delay + extra;
        if seconds.is_finite() && seconds > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }

    /// A new session (web-serve.py `Sessions.create`); None when the random source cannot be read (the sign-in is refused, 503).
    pub(super) fn create(
        &self,
        user: &str,
        realm: &str,
        role: Role,
        ip: &str,
        ua: &str,
    ) -> Option<SessionToken> {
        let mut bytes = [0u8; 32];
        self.host.kernel().fill_random(&mut bytes).ok()?;
        let token = SessionToken::from_random(bytes);
        let now = now_seconds();
        // never a cached fingerprint: a password may just have changed
        let fp = (realm == "local")
            .then(|| password::fingerprint(&self.settings, user))
            .filter(|fp| !fp.is_empty());
        let record = SessionRecord {
            user: user.to_owned(),
            realm: realm.to_owned(),
            role: Some(role.word().to_owned()),
            created: now,
            seen: now,
            ip: ip.to_owned(),
            ua: ua.chars().take(24).collect(),
            fp,
        };
        let mut state = self.state();
        state.sessions.insert(token.hash(), record);
        self.save(&mut state, now);
        Some(token)
    }

    /// Ends the session of `token` (web-serve.py `Sessions.drop`).
    pub(super) fn drop_token(&self, token: &str) {
        let mut state = self.state();
        state.sessions.remove(&session_hash(token));
        self.save(&mut state, now_seconds());
    }

    /// The live session of `token` with its role now, `seen` moved on (web-serve.py `Sessions.get`); None when there is none.
    pub(super) fn get(&self, token: &str) -> Option<SessionRecord> {
        if token.is_empty() {
            return None;
        }
        let key = session_hash(token);
        let now = now_seconds();
        let record = self.touched(&key, now)?;
        if record.realm != "domain" {
            return Some(record);
        }
        let role = self.person_role(&record.user, &record.realm, now);
        let mut state = self.state();
        match role {
            None => {
                state.sessions.remove(&key);
                self.save(&mut state, now);
                None
            }
            Some(role) => {
                let row = state.sessions.get_mut(&key)?;
                if row.role.as_deref() != Some(role.word()) {
                    row.role = Some(role.word().to_owned());
                    let changed = row.clone();
                    self.save(&mut state, now);
                    return Some(changed);
                }
                Some(row.clone())
            }
        }
    }

    /// The session of `key` after the checks that need no domain: a changed local password, idle, age, a domain session while locked.
    fn touched(&self, key: &str, now: f64) -> Option<SessionRecord> {
        let locked = self.locked();
        let mut state = self.state();
        let record = state.sessions.get(key)?.clone();
        let fp_changed = record.realm == "local"
            && record.fp.as_deref().is_some_and(|fp| {
                let now_fp = password::fingerprint(&self.settings, &record.user);
                !now_fp.is_empty() && now_fp != fp
            });
        if fp_changed || !record.is_live(now, self.settings.idle, self.settings.max_age, locked) {
            state.sessions.remove(key);
            self.save(&mut state, now);
            return None;
        }
        let row = state.sessions.get_mut(key)?;
        row.seen = now;
        let seen = row.clone();
        if now - state.saved_at > SEEN_WRITE {
            self.save(&mut state, now);
        }
        Some(seen)
    }

    /// The role of a domain session's person now (web-serve.py `_session_role`): the hourly answer of the owner cache; None = gone.
    fn person_role(&self, user: &str, realm: &str, now: f64) -> Option<Role> {
        let workgroup = &self.settings.workgroup;
        if workgroup.is_empty() {
            return None;
        }
        let plain = user.rsplit('\\').next().unwrap_or(user);
        self.owner_role(&format!("{workgroup}_{plain}"), realm, now)
    }

    /// The role of a token's owner now (web-serve.py `TokenAuth.owner_role` over `App._token_owner`): read at most once an hour, a day
    /// of grace while the domain controller is down, then viewer; None = gone.
    pub(super) fn owner_role(&self, owner: &str, realm: &str, now: f64) -> Option<Role> {
        let groups = self.groups();
        let mut resolver = DomainResolver {
            config: &self.config,
            settings: &self.settings,
            groups: &groups,
            locked: self.locked(),
        };
        let mut roles = self.roles.lock().unwrap_or_else(PoisonError::into_inner);
        roles.owner_role(now, owner, realm, &mut resolver)
    }
}
