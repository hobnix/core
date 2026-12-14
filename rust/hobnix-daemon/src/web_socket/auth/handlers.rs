//! The session operations in the order of web-serve.py `_login`, the logout branch of `do_POST`, `GET /api/session(s)` and
//! `_sessions_end`. The bodies are the ones Python sends, `features` included (step 4c).

use super::password::{self, Decision};
use super::service::Signin;
use super::{domain, is_user_name};
use crate::web_socket::page::now_seconds;
use hobnix_core::api::socket::{Password, Presented, SetCookie, SigninAnswer, SigninRequest};
use hobnix_core::auth::{Role, SessionRecord, csrf_for, csrf_ok, session_hash, sid};
use hobnix_core::log::Level;
use serde_json::{Value, json};

/// An answer without a cookie.
pub(super) fn answer(status: u16, body: Value) -> SigninAnswer {
    SigninAnswer {
        status,
        body,
        cookie: None,
        retry_after: None,
    }
}

/// The 429 of the throttle.
pub(super) fn too_many(wait: u64) -> SigninAnswer {
    SigninAnswer {
        retry_after: Some(wait),
        ..answer(
            429,
            json!({"error": format!("Too many tries. Wait {wait} seconds."), "retry_after": wait}),
        )
    }
}

/// The cookie of `value` for `max_age` seconds; an empty value with 0 clears it.
pub(super) fn cookie(value: &str, max_age: u64) -> Option<SetCookie> {
    Presented::new(value).map(|value| SetCookie { value, max_age })
}

const WRONG: &str = "Wrong user name or password.";

/// How a sign-in is refused: an answer as it is, or a failure the throttle counts (`deny` of `_login`, [`WRONG`] and the like).
enum Refusal {
    Answer(Box<SigninAnswer>),
    Denied(String, u16),
}

fn not_signed_in() -> SigninAnswer {
    answer(401, json!({"error": "not signed in"}))
}

fn expose(presented: Option<&Presented>) -> &str {
    presented.map_or("", Presented::expose)
}

impl Signin {
    /// The answer to one session operation.
    pub fn answer(&self, request: SigninRequest) -> SigninAnswer {
        match request {
            SigninRequest::Login {
                realm,
                user,
                password,
                client,
                ua,
                cookie,
            } => self.login(
                &realm,
                &user,
                &password,
                &client,
                &ua,
                expose(cookie.as_ref()),
            ),
            SigninRequest::Setup {
                token,
                password,
                client,
                ua,
                cookie,
            } => self.setup(
                token.expose(),
                password.expose(),
                &client,
                &ua,
                expose(cookie.as_ref()),
            ),
            SigninRequest::Logout { cookie, csrf } => {
                self.logout(expose(cookie.as_ref()), expose(csrf.as_ref()))
            }
            SigninRequest::Session { cookie } => self.session(cookie.expose()),
            SigninRequest::Sessions { cookie } => self.sessions(cookie.expose()),
            SigninRequest::SessionsEnd {
                cookie,
                csrf,
                id,
                client,
            } => self.gated(cookie.expose(), expose(csrf.as_ref()), |session| {
                self.end(cookie.expose(), &session, id.as_deref(), &client)
            }),
            SigninRequest::SessionsEndOthers {
                cookie,
                csrf,
                client,
            } => self.gated(cookie.expose(), expose(csrf.as_ref()), |session| {
                self.end_others(cookie.expose(), &session, &client)
            }),
            SigninRequest::Touch { cookie } => {
                answer(200, json!({"ok": self.get(cookie.expose()).is_some()}))
            }
        }
    }

    fn login(
        &self,
        realm: &str,
        user: &str,
        password: &Password,
        ip: &str,
        ua: &str,
        presented: &str,
    ) -> SigninAnswer {
        if !matches!(realm, "domain" | "local") || !is_user_name(user) {
            return answer(400, json!({"error": "Enter a user name and a password."}));
        }
        let keys = [
            format!("ip:{ip}"),
            format!("user:{realm}:{}", user.to_lowercase()),
        ];
        let wait = self
            .state()
            .throttle
            .wait(now_seconds(), &[keys[0].as_str()]);
        if wait > 0 {
            return too_many(wait);
        }
        let checked = if realm == "domain" {
            self.domain_login(user, password)
        } else if user == self.settings.local_user
            && password::local_password(&self.config, &self.settings, user, password.expose())
        {
            Ok((user.to_owned(), Role::Admin))
        } else {
            Err(Refusal::Denied(WRONG.to_owned(), 401))
        };
        let (name, role) = match checked {
            Ok(found) => found,
            Err(Refusal::Answer(refused)) => return *refused,
            Err(Refusal::Denied(message, status)) => {
                return self.login_refused(&keys, realm, user, ip, (message, status));
            }
        };
        self.state()
            .throttle
            .ok(&[keys[0].as_str(), keys[1].as_str()]);
        self.signed_in(&name, realm, role, ip, ua, presented)
    }

    /// `deny` of `_login`: counts the failure, waits the fail delay and the slowing of the user key, logs it, answers `refusal`.
    fn login_refused(
        &self,
        keys: &[String; 2],
        realm: &str,
        user: &str,
        ip: &str,
        (message, status): (String, u16),
    ) -> SigninAnswer {
        let now = now_seconds();
        let extra = {
            let mut state = self.state();
            let extra = state.throttle.slow(now, &keys[1], self.settings.fail_delay);
            state
                .throttle
                .failed(now, &[keys[0].as_str(), keys[1].as_str()]);
            extra
        };
        self.fail_wait(extra);
        self.journal.write(
            Level::Info,
            "web_login_refused",
            &[("realm", realm), ("user", user), ("from", ip)],
        );
        answer(status, json!({"error": message}))
    }

    /// The domain branch of `_login`: the name and role of a right password, else how it is refused.
    fn domain_login(&self, user: &str, password: &Password) -> Result<(String, Role), Refusal> {
        if self.settings.workgroup.is_empty() || self.locked() {
            return Err(Refusal::Answer(Box::new(answer(
                409,
                json!({"error": "Domain sign-in is not available (the storage is locked, so dc1 is down). Use the local admin."}),
            ))));
        }
        match password::domain_password(&self.config, &self.settings, user, password.expose()) {
            Decision::Undecided(why) => {
                self.journal.write(
                    Level::Warn,
                    "web_login_undecided",
                    &[("helper", "ntlm_auth"), ("why", &why)],
                );
                return Err(Refusal::Answer(Box::new(answer(
                    503,
                    json!({"error": "The domain could not check the password right now. Try again, or sign in as the local admin (see the server log)."}),
                ))));
            }
            Decision::Wrong => return Err(Refusal::Denied(WRONG.to_owned(), 401)),
            Decision::Right => {}
        }
        let groups = self.groups();
        let Some(role) = domain::role(&self.config, &self.settings, &groups, user) else {
            let message = format!(
                "Only members of {}, {} or {} can sign in.",
                groups.admin, groups.manager, groups.viewer
            );
            return Err(Refusal::Denied(message, 403));
        };
        Ok((
            format!("{}\\{}", self.settings.workgroup, user.to_lowercase()),
            role,
        ))
    }

    /// Ends the presented cookie (no session fixation), makes the session and answers like `_login` / `_setup`.
    pub(super) fn signed_in(
        &self,
        name: &str,
        realm: &str,
        role: Role,
        ip: &str,
        ua: &str,
        presented: &str,
    ) -> SigninAnswer {
        if !presented.is_empty() {
            self.drop_token(presented);
        }
        let Some(token) = self.create(name, realm, role, ip, ua) else {
            return answer(
                503,
                json!({"error": "The server has no random source right now. Try again."}),
            );
        };
        self.journal.write(
            Level::Info,
            "web_login",
            &[("user", name), ("role", role.word()), ("from", ip)],
        );
        let body = json!({"user": name, "realm": realm, "role": role, "csrf": csrf_for(token.expose()), "features": self.features()});
        let max_age = std::time::Duration::try_from_secs_f64(self.settings.max_age)
            .map_or(0, |age| age.as_secs());
        SigninAnswer {
            cookie: cookie(token.expose(), max_age),
            ..answer(200, body)
        }
    }

    fn logout(&self, token: &str, csrf: &str) -> SigninAnswer {
        if self.get(token).is_some() && !csrf_ok(token, csrf) {
            return answer(403, json!({"error": "csrf"}));
        }
        if !token.is_empty() {
            self.drop_token(token);
        }
        SigninAnswer {
            cookie: cookie("", 0),
            ..answer(200, json!({"ok": true}))
        }
    }

    fn session(&self, token: &str) -> SigninAnswer {
        let Some(session) = self.get(token) else {
            return not_signed_in();
        };
        let role = Role::from_session(session.role.as_deref());
        answer(
            200,
            json!({"user": session.user, "realm": session.realm, "role": role, "csrf": csrf_for(token), "features": self.features()}),
        )
    }

    fn sessions(&self, token: &str) -> SigninAnswer {
        let Some(session) = self.get(token) else {
            return not_signed_in();
        };
        let mut rows = self.listing(token);
        if Role::from_session(session.role.as_deref()) != Role::Admin {
            rows.retain(|row| {
                row.get("user").and_then(Value::as_str) == Some(session.user.as_str())
            });
        }
        answer(200, json!({"sessions": rows}))
    }

    /// The gate of `do_POST`: a session and its CSRF token, then `then`.
    fn gated(
        &self,
        token: &str,
        csrf: &str,
        then: impl FnOnce(SessionRecord) -> SigninAnswer,
    ) -> SigninAnswer {
        let Some(session) = self.get(token) else {
            return not_signed_in();
        };
        if !csrf_ok(token, csrf) {
            return answer(403, json!({"error": "csrf"}));
        }
        then(session)
    }

    /// Every session that has not ended, newest activity first (no token, no full hash).
    fn listing(&self, token: &str) -> Vec<Value> {
        let now = now_seconds();
        let current = sid(token);
        let state = self.state();
        let mut rows: Vec<(&String, &SessionRecord)> = state
            .sessions
            .iter()
            .filter(|(_, session)| {
                now - session.seen <= self.settings.idle
                    && now - session.created <= self.settings.max_age
            })
            .collect();
        rows.sort_by(|left, right| right.1.seen.total_cmp(&left.1.seen));
        rows.into_iter()
            .map(|(key, session)| {
                let id: String = key.chars().take(16).collect();
                json!({"id": id, "user": session.user, "realm": session.realm, "created": session.created, "seen": session.seen,
                       "ip": session.ip, "ua": session.ua, "current": id == current})
            })
            .collect()
    }

    fn end(
        &self,
        token: &str,
        session: &SessionRecord,
        id: Option<&str>,
        ip: &str,
    ) -> SigninAnswer {
        let none = || answer(404, json!({"error": "no such session"}));
        let mine = (Role::from_session(session.role.as_deref()) != Role::Admin)
            .then_some(session.user.as_str());
        let Some(id) = id.filter(|id| {
            id.len() == 16
                && id
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        }) else {
            return none();
        };
        let now = now_seconds();
        let mut state = self.state();
        let ended: Vec<String> = state
            .sessions
            .keys()
            .filter(|key| key.starts_with(id))
            .cloned()
            .collect();
        let who = ended
            .first()
            .and_then(|key| state.sessions.get(key))
            .map(|row| row.user.clone())
            .unwrap_or_default();
        if ended.is_empty() || mine.is_some_and(|mine| mine != who) {
            return none();
        }
        for key in &ended {
            state.sessions.remove(key);
        }
        self.save(&mut state, now);
        drop(state);
        self.journal.write(
            Level::Info,
            "web_session_ended",
            &[
                ("by", &session.user),
                ("session", id),
                ("user", &who),
                ("from", ip),
            ],
        );
        if session_hash(token).starts_with(id) {
            return SigninAnswer {
                cookie: cookie("", 0),
                ..answer(200, json!({"ok": true, "ended": 1, "current": true}))
            };
        }
        answer(200, json!({"ok": true, "ended": 1}))
    }

    fn end_others(&self, token: &str, session: &SessionRecord, ip: &str) -> SigninAnswer {
        let mine = (Role::from_session(session.role.as_deref()) != Role::Admin)
            .then_some(session.user.as_str());
        let current = session_hash(token);
        let now = now_seconds();
        let mut state = self.state();
        let before = state.sessions.len();
        state
            .sessions
            .retain(|key, row| *key == current || mine.is_some_and(|mine| mine != row.user));
        let ended = before - state.sessions.len();
        if ended > 0 {
            self.save(&mut state, now);
        }
        drop(state);
        self.journal.write(
            Level::Info,
            "web_sessions_ended",
            &[
                ("by", &session.user),
                ("ended", &ended.to_string()),
                ("from", ip),
            ],
        );
        answer(200, json!({"ok": true, "ended": ended}))
    }
}
