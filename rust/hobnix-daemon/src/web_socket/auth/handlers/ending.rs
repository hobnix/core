//! Ending sessions: one by its id, or all the others of the caller (`_sessions_end`).

use super::super::service::Signin;
use super::{answer, cookie};
use crate::web_socket::page::now_seconds;
use hobnix_core::api::socket::SigninAnswer;
use hobnix_core::auth::{Role, SessionRecord, session_hash};
use hobnix_core::log::Level;
use serde_json::json;

impl Signin {
    pub(super) fn end(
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

    pub(super) fn end_others(
        &self,
        token: &str,
        session: &SessionRecord,
        ip: &str,
    ) -> SigninAnswer {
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
