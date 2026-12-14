//! The URL of a request: its parts, and the form of it that may stand in an error text.

use super::HttpError;

/// Host, port and path (with the query) of an `http://` URL.
pub(super) fn parse_url(url: &str) -> Result<(String, u16, String), HttpError> {
    if url.starts_with("https://") {
        return Err(HttpError::TlsUnsupported);
    }
    let bad = || HttpError::BadUrl(redact_url(url));
    let rest = url.strip_prefix("http://").ok_or_else(bad)?;
    let (auth, path) = rest
        .find('/')
        .and_then(|i| rest.split_at_checked(i))
        .unwrap_or((rest, "/"));
    if auth.is_empty() || auth.contains('@') || path.contains(['\r', '\n', ' ']) {
        return Err(bad());
    }
    let (host, port) = host_and_port(auth).ok_or_else(bad)?;
    Ok((host.to_string(), port, path.to_string()))
}

/// `host[:port]` or `[IPv6 address][:port]` as its two parts, port 80 without one. `None` for a `[` that is not closed and for a port
/// that is not a number up to 65535: the [`HttpError::BadUrl`] that the caller makes of it says no more than the URL.
fn host_and_port(authority: &str) -> Option<(&str, u16)> {
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, Some(port))
    } else {
        (authority, None)
    };
    let port = match port {
        Some(text) => text.parse().ok()?,
        None => 80,
    };
    Some((host, port))
}

/// The URL for an error text: the query and fragment become `?***`, a userinfo part `***@` (either can carry a key).
///
/// A pasted password may hold `/`, `?` or `#` unencoded, so everything before the LAST `@` goes (an `@` in the path or query hides the
/// host too: too much hidden is fine in an error text, too little is not); only a well-formed scheme is kept in front of it.
fn redact_url(url: &str) -> String {
    let (head, rest) = match url.rsplit_once('@') {
        Some((before, after)) => {
            let scheme = before
                .split_once("://")
                .map(|(scheme, _)| scheme)
                .filter(|scheme| {
                    !scheme.is_empty()
                        && scheme.chars().all(|character| {
                            character.is_ascii_alphanumeric()
                                || matches!(character, '+' | '-' | '.')
                        })
                });
            (
                scheme.map_or_else(|| "***@".to_string(), |scheme| format!("{scheme}://***@")),
                after,
            )
        }
        None => (String::new(), url),
    };
    match rest.split_once(['?', '#']) {
        Some((base, _)) => format!("{head}{base}?***"),
        None => format!("{head}{rest}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            parse_url("http://127.0.0.1:8096/System/Info?x=1").unwrap(),
            ("127.0.0.1".into(), 8096, "/System/Info?x=1".into())
        );
        assert_eq!(parse_url("http://h").unwrap(), ("h".into(), 80, "/".into()));
        assert_eq!(parse_url("http://[::1]:9/a").unwrap().0, "::1");
        assert!(matches!(
            parse_url("https://h/"),
            Err(HttpError::TlsUnsupported)
        ));
        assert!(parse_url("ftp://h").is_err());
        assert!(parse_url("http://u@h/").is_err());
    }

    #[test]
    fn ipv6_addresses_and_bad_ports() {
        assert_eq!(
            parse_url("http://[::1]/a").unwrap(),
            ("::1".into(), 80, "/a".into())
        );
        for url in [
            "http://[::1/a",
            "http://[::1]:x/a",
            "http://[::1]:/a",
            "http://h:65536/a",
            "http://h:/a",
        ] {
            let error = parse_url(url).unwrap_err();
            assert_eq!(error.to_string(), format!("bad url: {url}"));
        }
    }

    #[test]
    fn bad_url_does_not_show_query_or_userinfo() {
        for url in [
            "http://u:pw-9d2e@h/a?api_key=key-4f1c9a",
            "ftp://h/x?api_key=key-4f1c9a",
            "http://h/a b?api_key=key-4f1c9a#pw-9d2e",
            "pw-9d2e@h?api_key=key-4f1c9a",
            "http://h:notaport/?token=key-4f1c9a",
        ] {
            let error = parse_url(url).unwrap_err();
            for shown in [error.to_string(), format!("{error:?}")] {
                assert!(!shown.contains("key-4f1c9a"), "{shown}");
                assert!(!shown.contains("pw-9d2e"), "{shown}");
            }
        }
        let without_query = parse_url("ftp://h:1/x?y=1").unwrap_err();
        assert_eq!(without_query.to_string(), "bad url: ftp://h:1/x?***");
        let without_userinfo = parse_url("http://u:p@h/x").unwrap_err();
        assert_eq!(without_userinfo.to_string(), "bad url: http://***@h/x");
    }

    #[test]
    fn bad_url_hides_a_password_with_slash_question_mark_or_hash() {
        for url in [
            "http://u:pa?ss-9d2e@h/x",
            "http://u:pa/ss-9d2e@h/x",
            "http://u:pa#ss-9d2e@h/x",
            "ftp://u:pa?ss-9d2e@h",
            "u@x://pa?ss-9d2e@h",
        ] {
            let error = parse_url(url).unwrap_err();
            for shown in [error.to_string(), format!("{error:?}")] {
                assert!(!shown.contains("pa"), "{url}: {shown}");
                assert!(!shown.contains("9d2e"), "{url}: {shown}");
            }
        }
        let with_query = parse_url("http://u:pa/ss@h/x?k=1").unwrap_err();
        assert_eq!(with_query.to_string(), "bad url: http://***@h/x?***");
        let with_fragment = parse_url("ftp://h/x#frag").unwrap_err();
        assert_eq!(with_fragment.to_string(), "bad url: ftp://h/x?***");
    }
}
