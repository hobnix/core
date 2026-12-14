//! The session operations of the web socket (#1430 step 4a): sign-in, sign-out, the session list and `seen`, in the order of the
//! handlers of web-serve.py. hobnixd is the one writer of `sessions.json` while `signin` is in `webRustRoutes` (ADR 0037 rule 13); without
//! it every session operation is refused with `daemon.disabled` and the file is never written.
//!
//! The exchange runs on the blocking pool, so the fail delay is a sleep of that thread, never of the runtime. Bearer tokens, the role
//! of each row and the audit actor (step 4b) are in [`access`]; the `features` of the answers (step 4c) are in [`features`].

pub mod access;
mod bearer;
pub mod domain;
pub mod features;
mod handlers;
pub mod password;
mod service;
pub mod session_file;
mod setup;

pub use access::Principal;
pub use service::Signin;
pub use setup::private_client;

use std::path::PathBuf;

/// The values of the sign-in, from the unit's environment with the names and defaults of web-serve.py `Config`.
#[derive(Debug, Clone)]
pub struct AuthSettings {
    /// The `NetBIOS` name of the domain; empty = local account only (`HS_WEB_WORKGROUP`).
    pub workgroup: String,
    /// The group of admins (`HS_WEB_ADMIN_GROUP`).
    pub admin_group: String,
    /// The app-manager group when the setting `webAppManagerGroup` is empty (`HS_WEB_APP_GROUP`).
    pub manager_group: String,
    /// The viewer group when the setting `webViewerGroup` is empty (`HS_WEB_VIEWER_GROUP`).
    pub viewer_group: String,
    /// The local admin (`HS_WEB_LOCAL_USER`).
    pub local_user: String,
    /// Seconds a session may stay unused (`HS_WEB_IDLE_MINUTES` × 60).
    pub idle: f64,
    /// Seconds a session lives at most (`HS_WEB_MAX_HOURS` × 3600).
    pub max_age: f64,
    /// Seconds every failed sign-in waits (`HS_WEB_FAIL_DELAY`).
    pub fail_delay: f64,
    /// The helpers (`HS_WEB_NTLM_AUTH`, `HS_WEB_WBINFO`, `HS_WEB_CHKPWD`, `HS_WEB_CHPASSWD`).
    pub ntlm_auth: String,
    /// See `ntlm_auth`.
    pub wbinfo: String,
    /// See `ntlm_auth`.
    pub chkpwd: String,
    /// See `ntlm_auth`.
    pub chpasswd: String,
    /// The password file the local fingerprint is read from (`HS_WEB_SHADOW`).
    pub shadow: PathBuf,
    /// The session file (`HS_WEB_SESSION_FILE`); None = sessions stay in memory.
    pub session_file: Option<PathBuf>,
    /// The token file when `HS_TOKEN_FILE` names one; None = the place of the configuration (`HS_STATE_DIR`).
    pub token_file: Option<PathBuf>,
    /// The least role of every `hs sys` row (`HS_WEB_ROLES_FILE`, else `lib/sys-roles.tsv` in `HS_SCRIPTS`); None or unreadable = admin
    /// for every row, as web-serve.py `RoleTable`.
    pub roles_file: Option<PathBuf>,
    /// Where the `features` of the answers come from (step 4c).
    pub features: features::FeatureSettings,
}

impl AuthSettings {
    /// The settings of this process's environment.
    pub fn from_env() -> AuthSettings {
        AuthSettings::from_vars(|name| std::env::var(name).ok())
    }

    /// The settings through `var`.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> AuthSettings {
        let text = |name: &str, default: &str| var(name).unwrap_or_else(|| default.to_owned());
        let number = |name: &str, default: f64| {
            var(name)
                .and_then(|value| value.trim().parse::<f64>().ok())
                .unwrap_or(default)
        };
        AuthSettings {
            workgroup: text("HS_WEB_WORKGROUP", ""),
            admin_group: text("HS_WEB_ADMIN_GROUP", "Domain Admins"),
            manager_group: text("HS_WEB_APP_GROUP", "hn-app-managers"),
            viewer_group: text("HS_WEB_VIEWER_GROUP", "hn-viewers"),
            local_user: text("HS_WEB_LOCAL_USER", "adminuser"),
            idle: number("HS_WEB_IDLE_MINUTES", 480.0) * 60.0,
            max_age: number("HS_WEB_MAX_HOURS", 12.0) * 3600.0,
            fail_delay: number("HS_WEB_FAIL_DELAY", 1.0),
            ntlm_auth: text("HS_WEB_NTLM_AUTH", "ntlm_auth"),
            wbinfo: text("HS_WEB_WBINFO", "wbinfo"),
            chkpwd: text("HS_WEB_CHKPWD", "/run/wrappers/bin/unix_chkpwd"),
            chpasswd: text("HS_WEB_CHPASSWD", "chpasswd"),
            shadow: PathBuf::from(text("HS_WEB_SHADOW", "/etc/shadow")),
            session_file: Some(text("HS_WEB_SESSION_FILE", "/run/hs-web/sessions.json"))
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
            token_file: var("HS_TOKEN_FILE")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
            roles_file: var("HS_WEB_ROLES_FILE")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    var("HS_SCRIPTS")
                        .filter(|path| !path.is_empty())
                        .map(|folder| PathBuf::from(folder).join("lib/sys-roles.tsv"))
                }),
            features: features::FeatureSettings::from_vars(&var),
        }
    }
}

/// web-serve.py `USER_RE`: a letter or digit, then up to 63 of letters, digits, `.`, `_`, `-`.
pub fn is_user_name(user: &str) -> bool {
    let mut bytes = user.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && user.len() <= 64
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests;
