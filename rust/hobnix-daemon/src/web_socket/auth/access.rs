//! Who a request runs as and whether it may (#1430 step 4b): web-serve.py `_session`, `_csrf_ok`, `_bearer_refused` and `_allowed` in
//! their order. [`Signin::authenticate`] and [`Signin::allowed`] are the functions the handlers of #1431 call; the `auth` operation of
//! the socket runs both. hobnix-web never claims a role: hobnixd decides it from the cookie or the token.

use super::service::Signin;
use hobnix_core::api::socket::{AuthOutcome, AuthRequest, Credential, Presented};
use hobnix_core::auth::{Actor, Role, TOKEN_CHANGE_ALLOWED, TOKEN_DENIED, csrf_ok, role_ok};
use hobnix_core::log::Level;

/// The person or token a request runs for, once its credential was good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// The signed-in name (`WORKGROUP\user` for a domain session) or the token's owner (`WORKGROUP_user`).
    pub user: String,
    /// `domain` or `local`.
    pub realm: String,
    /// The role the request runs with (for a token: the lower of the token's and its owner's now).
    pub role: Role,
    /// The id of the bearer token; None for a cookie session.
    pub token: Option<String>,
}

impl Principal {
    /// The `HS_ACTOR` value of every command run for this request: the person, or `<owner> via token <id>`, in the audit form.
    pub fn actor(&self) -> String {
        match &self.token {
            None => Actor::Person(self.user.clone()),
            Some(id) => Actor::Token {
                owner: self.user.clone(),
                id: id.clone(),
            },
        }
        .audit_name()
    }

    /// The answer that lets the request run.
    fn outcome(self) -> AuthOutcome {
        AuthOutcome::Allowed {
            actor: self.actor(),
            user: self.user,
            realm: self.realm,
            role: self.role,
        }
    }
}

/// A refusal with the `error` of web-serve.py and no role fields.
pub(super) fn refused(
    status: u16,
    error: impl Into<String>,
    retry_after: Option<u64>,
    bearer: bool,
) -> AuthOutcome {
    AuthOutcome::Refused {
        status,
        error: error.into(),
        retry_after,
        bearer,
        required: None,
        role: None,
    }
}

/// The 403 of the role check: its body names both roles.
fn role_refused(error: String, required: Role, have: Role) -> AuthOutcome {
    AuthOutcome::Refused {
        status: 403,
        error,
        retry_after: None,
        bearer: false,
        required: Some(required),
        role: Some(have),
    }
}

impl Signin {
    /// The answer to the `auth` operation: the credential, then the role of the row. A package entry's own role is not known here yet,
    /// so `ext <package> <verb>` rows need admin (as web-serve.py when the entry is gone) until the package allowlist is in Rust (#1431).
    pub fn check(&self, request: &AuthRequest) -> AuthOutcome {
        let words: Vec<&str> = request.words.iter().map(String::as_str).collect();
        let verdict = self
            .authenticate(&request.credential, &request.client, request.change)
            .and_then(|principal| {
                self.allowed(&principal, &words, request.change, &[])
                    .map(|()| principal)
            });
        match verdict {
            Ok(principal) => principal.outcome(),
            Err(outcome) => outcome,
        }
    }

    /// Who presented `credential` from `client` (the address after the proxy rules). A cookie needs a live session and, on a change,
    /// its CSRF token (constant time); a bearer token goes through the address throttle, the id limiter, the token file and its
    /// owner's role now.
    ///
    /// # Errors
    /// The refusal web-serve.py answers: 401 `not signed in`, 403 `csrf`, or the 401/429 of a refused token.
    pub fn authenticate(
        &self,
        credential: &Credential,
        client: &str,
        change: bool,
    ) -> Result<Principal, AuthOutcome> {
        match credential {
            Credential::Bearer { header } => self.bearer(header.expose(), client),
            Credential::Cookie { token, csrf } => {
                let token = token.expose();
                let Some(session) = self.get(token) else {
                    return Err(refused(401, "not signed in", None, false));
                };
                if change && !csrf_ok(token, csrf.as_ref().map_or("", Presented::expose)) {
                    return Err(refused(403, "csrf", None, false));
                }
                Ok(Principal {
                    role: Role::from_session(session.role.as_deref()),
                    user: session.user,
                    realm: session.realm,
                    token: None,
                })
            }
        }
    }

    /// The one role check (ADR 0012 decision 3) for `words`, the words after `hs sys` (empty: a page that only needs a session).
    /// `package_roles` are the roles of the package entries that match an `ext` call. A token never gets the areas of `TOKEN_DENIED`
    /// and changes only the areas of `TOKEN_CHANGE_ALLOWED`, whatever its role.
    ///
    /// # Errors
    /// The 403 of web-serve.py, with the role needed and the role held.
    pub fn allowed(
        &self,
        principal: &Principal,
        words: &[&str],
        change: bool,
        package_roles: &[Role],
    ) -> Result<(), AuthOutcome> {
        let have = principal.role;
        let first = words.first().copied();
        if let Some(id) = &principal.token {
            let denied = first.is_some_and(|word| TOKEN_DENIED.contains(&word));
            let changes = first.is_some_and(|word| TOKEN_CHANGE_ALLOWED.contains(&word));
            if denied || (change && !changes) {
                let what = words.iter().take(2).copied().collect::<Vec<_>>().join(" ");
                self.journal.write(
                    Level::Info,
                    "web_token_denied",
                    &[("id", id), ("words", &what)],
                );
                return Err(role_refused(
                    "A token cannot use this.".to_owned(),
                    Role::Admin,
                    have,
                ));
            }
        }
        if words.is_empty() {
            return Ok(());
        }
        let need = self.table.need_with_package(words, package_roles);
        if role_ok(have, need) {
            return Ok(());
        }
        let what = words.iter().take(3).copied().collect::<Vec<_>>().join(" ");
        self.journal.write(
            Level::Info,
            "web_role_refused",
            &[
                ("user", &principal.user),
                ("role", have.word()),
                ("words", &what),
                ("needs", need.word()),
            ],
        );
        let error = format!(
            "Your role ({}) may not do this. It needs {}.",
            have.word(),
            need.word()
        );
        Err(role_refused(error, need, have))
    }
}
