//! The password checks of web-serve.py `Auth`: `ntlm_auth` for the domain, `unix_chkpwd` for the local admin, `chpasswd` for the first
//! setup. The password goes on the helper's input only (`hobnix_core::system::run_with_stdin`), never in an argument.

use super::AuthSettings;
use hobnix_core::Secret;
use hobnix_core::system::{Config, run_with_stdin};
use std::time::Duration;

/// How long `ntlm_auth` may take.
const NTLM_TIME: Duration = Duration::from_secs(15);
/// How long `unix_chkpwd` and `chpasswd` may take.
const LOCAL_TIME: Duration = Duration::from_secs(10);

/// Python `urllib.parse.quote(text, safe="")`: every byte but `A-Za-z0-9_.-~` as `%XX` of its UTF-8.
pub fn pct(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.extend(
                char::from_digit(u32::from(byte >> 4), 16)
                    .map(|character| character.to_ascii_uppercase()),
            );
            out.extend(
                char::from_digit(u32::from(byte & 15), 16)
                    .map(|character| character.to_ascii_uppercase()),
            );
        }
    }
    out
}

/// What `ntlm_auth` said: the password is right, wrong, or the helper could not decide (winbind or the domain controller is in trouble).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// `OK`.
    Right,
    /// `ERR`.
    Wrong,
    /// Anything else, or the helper did not run: why, for the log (the exit code and the first 120 characters of its answer, as
    /// web-serve.py logs them; never the line it got).
    Undecided(String),
}

/// Asks `ntlm_auth` (squid-2.5-basic) whether `password` is the domain password of `user`. The line `<WG>\<pct user> <pct password>`
/// is written on its input.
pub fn domain_password(
    config: &Config,
    settings: &AuthSettings,
    user: &str,
    password: &str,
) -> Decision {
    let line = Secret::new(format!(
        "{}\\{} {}\n",
        settings.workgroup,
        pct(user),
        pct(password)
    ));
    let domain = format!("--domain={}", settings.workgroup);
    let args = ["--helper-protocol=squid-2.5-basic", domain.as_str()];
    match run_with_stdin(config, &settings.ntlm_auth, &args, Some(&line), NTLM_TIME) {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            let text = text.trim();
            if text.starts_with("OK") {
                Decision::Right
            } else if text.starts_with("ERR") {
                Decision::Wrong
            } else {
                // the helper failing, not the person typing a wrong password; the caller logs it, never the line it got
                let code = output
                    .code
                    .map_or_else(|| "-".to_owned(), |code| code.to_string());
                let out: String = text.chars().take(120).collect();
                Decision::Undecided(format!("did not decide: rc={code} out={out:?}"))
            }
        }
        Err(error) => Decision::Undecided(format!("could not run: {}", error.kind())),
    }
}

/// True when `password` is the local password of `user` (`unix_chkpwd <user> nonull`, the password and a NUL on its input). An empty
/// password never passes.
pub fn local_password(
    config: &Config,
    settings: &AuthSettings,
    user: &str,
    password: &str,
) -> bool {
    if password.is_empty() {
        return false;
    }
    let input = Secret::new(format!("{password}\0"));
    run_with_stdin(
        config,
        &settings.chkpwd,
        &[user, "nonull"],
        Some(&input),
        LOCAL_TIME,
    )
    .is_ok_and(|output| output.code == Some(0))
}

/// First setup only: sets the local password of `user` (`chpasswd`, the line `user:password` on its input); true when it accepted.
pub fn set_local_password(
    config: &Config,
    settings: &AuthSettings,
    user: &str,
    password: &str,
) -> bool {
    let input = Secret::new(format!("{user}:{password}\n"));
    run_with_stdin(config, &settings.chpasswd, &[], Some(&input), LOCAL_TIME)
        .is_ok_and(|output| output.code == Some(0))
}

/// The sha256 hex of the password field of `user` in the shadow file of `settings`; empty when it cannot be read (no evidence).
pub fn fingerprint(settings: &AuthSettings, user: &str) -> String {
    let Ok(text) = std::fs::read_to_string(&settings.shadow) else {
        return String::new();
    };
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| *name == user)
        .and_then(|(_, rest)| rest.split(':').next())
        .map(hobnix_core::auth::sha256_hex)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pct_matches_python_quote_with_nothing_safe() {
        assert_eq!(pct("anna"), "anna");
        assert_eq!(pct("a.b_c-d~e"), "a.b_c-d~e");
        assert_eq!(pct("p@ss w/rd%"), "p%40ss%20w%2Frd%25");
        assert_eq!(pct("ü+:\\"), "%C3%BC%2B%3A%5C");
    }

    #[test]
    fn the_fingerprint_is_the_sha256_of_the_password_field() {
        let path = std::env::temp_dir().join(format!("hobnixd-shadow-{}", std::process::id()));
        std::fs::write(&path, "root:!:1::\nadminuser:$6$abc:2::\n").unwrap();
        let settings = AuthSettings {
            shadow: path,
            ..AuthSettings::from_vars(|_| None)
        };
        assert_eq!(
            fingerprint(&settings, "adminuser"),
            hobnix_core::auth::sha256_hex("$6$abc")
        );
        assert_eq!(fingerprint(&settings, "nobody"), "");
    }
}
