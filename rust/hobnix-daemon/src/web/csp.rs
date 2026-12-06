//! The Content-Security-Policy of `_headers` in `scripts/web-serve.py`: `CSP` with `connect-src` from `wt.csp_connect` of
//! `scripts/web_terminal.py` when the browser terminal is on, else `'self'`. Without the daemon the terminal counts as off (ADR 0037 rule 11).

use regex::Regex;
use std::sync::LazyLock;

/// `HOST_RE` of `web_terminal.py`: a plain `host[:port]` (a name or a bracketed IPv6 address).
static HOST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?|\[[0-9A-Fa-f:]{2,45}\])(?::[0-9]{1,5})?$",
    )
    .ok()
});

/// `csp_connect`: `'self'` plus the WebSocket of this very host, only when the Host header is a plain `host[:port]`.
fn connect(host: &str, is_https: bool) -> String {
    let plain = HOST.as_ref().is_some_and(|pattern| pattern.is_match(host));
    if !plain {
        "'self'".to_string()
    } else if is_https {
        format!("'self' wss://{host}")
    } else {
        format!("'self' wss://{host} ws://{host}")
    }
}

/// The policy of an answer: `host` is the Host header (Latin-1 text), `terminal` whether the browser terminal is on.
pub(crate) fn policy(host: &str, is_https: bool, terminal: bool) -> String {
    let connect = if terminal {
        connect(host, is_https)
    } else {
        "'self'".to_string()
    };
    format!(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; \
         connect-src {connect}; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_terminal_connect_is_self() {
        let csp = policy("homebox:8480", false, false);
        assert!(csp.contains("; connect-src 'self'; base-uri"));
        assert_eq!(csp, super::super::reply::CSP);
    }

    #[test]
    fn the_terminal_names_the_websocket_of_a_plain_host() {
        assert!(
            policy("homebox:8480", false, true)
                .contains("connect-src 'self' wss://homebox:8480 ws://homebox:8480;")
        );
        assert!(
            policy("[fd00::1]:8480", true, true)
                .contains("connect-src 'self' wss://[fd00::1]:8480;")
        );
        for odd in [
            "",
            "a b",
            "-x",
            "x.",
            "host:123456",
            "h\u{e9}",
            "x;y",
            "host\n",
        ] {
            assert!(
                policy(odd, false, true).contains("connect-src 'self';"),
                "{odd:?}"
            );
        }
    }
}
