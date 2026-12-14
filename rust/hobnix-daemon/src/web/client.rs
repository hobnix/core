//! Client address and HTTPS (ADR 0037 rule 3): today's rules of `_client` and `_https` in scripts/web-serve.py, decided here from the
//! peer of the TCP connection, then handed to `web-serve.py` in `X-Forwarded-For` and `X-Forwarded-Proto`, which it trusts on its socket
//! only. Forwarded headers count only from a loopback peer; a client elsewhere cannot forge them.

use super::text::{header_text, python_strip};
use hyper::HeaderMap;
use hyper::header::HeaderValue;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// `X-Forwarded-For`.
const FORWARDED_FOR: &str = "x-forwarded-for";

/// `X-Forwarded-Proto`.
const FORWARDED_PROTO: &str = "x-forwarded-proto";

/// Who sent a request, as web-serve.py decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Client {
    /// The address the login throttle and the pairing door count.
    pub(crate) address: String,
    /// The request came over HTTPS (through `tailscale serve`).
    pub(crate) is_https: bool,
}

/// What the rules depend on besides the request (`HS_WEB_SECURE`, `HS_WEB_TRUST_PROXY`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Proxies {
    /// `tailscale serve` is in front.
    pub(crate) is_secure: bool,
    /// A local proxy names the client in `X-Forwarded-For`.
    pub(crate) is_proxy_trusted: bool,
}

/// web-serve.py compares the address text with `127.0.0.1` and `::1`; the listener is IPv4 only, so only the first can come.
fn is_loopback(peer: SocketAddr) -> bool {
    peer.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// `[0-9a-fA-F:.]{3,45}` as a whole.
fn is_address_like(text: &str) -> bool {
    (3..=45).contains(&text.chars().count())
        && text
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == ':' || character == '.')
}

impl Client {
    /// The client of a request from `peer` with `headers`.
    pub(crate) fn of(peer: SocketAddr, headers: &HeaderMap, proxies: Proxies) -> Client {
        let peer_is_loopback = is_loopback(peer);
        let mut address = peer.ip().to_string();
        if proxies.is_proxy_trusted && peer_is_loopback {
            // the LAST entry: the one our own proxy added; the first one is whatever the client wrote
            let forwarded = header_text(headers, FORWARDED_FOR);
            let last = python_strip(forwarded.rsplit(',').next().unwrap_or_default());
            if is_address_like(last) {
                address = last.to_string();
            }
        }
        let proto = header_text(headers, FORWARDED_PROTO);
        let is_https = proxies.is_secure
            && peer_is_loopback
            && !python_strip(&proto).eq_ignore_ascii_case("http");
        Client { address, is_https }
    }

    /// Replaces the forwarded headers of `headers` with this client's, for `web-serve.py` on its socket.
    pub(crate) fn mark(&self, headers: &mut HeaderMap) {
        headers.remove(FORWARDED_FOR);
        headers.remove(FORWARDED_PROTO);
        // the address is an IP address or matches `is_address_like`, both valid header text
        if let Ok(value) = HeaderValue::from_str(&self.address) {
            headers.insert(FORWARDED_FOR, value);
        }
        let proto = if self.is_https { "https" } else { "http" };
        headers.insert(FORWARDED_PROTO, HeaderValue::from_static(proto));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: &str = "127.0.0.1:50000";
    const LAN: &str = "192.168.1.5:50000";

    fn client(
        peer: &str,
        pairs: &[(&str, &str)],
        is_secure: bool,
        is_proxy_trusted: bool,
    ) -> Client {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(
                hyper::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        let proxies = Proxies {
            is_secure,
            is_proxy_trusted,
        };
        Client::of(peer.parse().unwrap(), &headers, proxies)
    }

    fn expect(address: &str, is_https: bool) -> Client {
        Client {
            address: address.to_string(),
            is_https,
        }
    }

    #[test]
    fn plain_http_from_the_home_network_is_the_peer_and_not_https() {
        let forged = [
            ("X-Forwarded-For", "10.9.9.9"),
            ("X-Forwarded-Proto", "https"),
        ];
        assert_eq!(
            client(LAN, &forged, false, false),
            expect("192.168.1.5", false)
        );
        // with both settings on, a client that is not loopback still forges nothing
        assert_eq!(
            client(LAN, &forged, true, true),
            expect("192.168.1.5", false)
        );
    }

    #[test]
    fn tailscale_serve_names_the_client_and_is_https() {
        let serve = [("X-Forwarded-For", "6.6.6.6, 100.101.102.103")];
        assert_eq!(
            client(LOOPBACK, &serve, true, true),
            expect("100.101.102.103", true)
        );
        let proto = [
            ("X-Forwarded-For", "100.64.0.9"),
            ("X-Forwarded-Proto", " HTTPS "),
        ];
        assert_eq!(
            client(LOOPBACK, &proto, true, true),
            expect("100.64.0.9", true)
        );
    }

    #[test]
    fn the_gateway_says_http_and_is_not_https_with_webtailscale_on() {
        let gateway = [
            ("X-Forwarded-For", "192.168.1.20"),
            ("X-Forwarded-Proto", "http"),
        ];
        assert_eq!(
            client(LOOPBACK, &gateway, true, true),
            expect("192.168.1.20", false)
        );
        let upper = [("X-Forwarded-Proto", " Http")];
        assert_eq!(
            client(LOOPBACK, &upper, true, true),
            expect("127.0.0.1", false)
        );
    }

    #[test]
    fn without_proxy_trust_the_forwarded_address_is_not_used() {
        let header = [("X-Forwarded-For", "100.64.0.9")];
        assert_eq!(
            client(LOOPBACK, &header, false, false),
            expect("127.0.0.1", false)
        );
        assert_eq!(
            client(LOOPBACK, &header, true, false),
            expect("127.0.0.1", true)
        );
    }

    #[test]
    fn an_entry_that_is_no_address_leaves_the_peer() {
        for value in ["", "x", "ab", "evil.example", "1.2.3.4, ", &"1".repeat(46)] {
            let header = [("X-Forwarded-For", value)];
            assert_eq!(
                client(LOOPBACK, &header, false, true).address,
                "127.0.0.1",
                "{value}"
            );
        }
        let header = [("X-Forwarded-For", "fd7a::1")];
        assert_eq!(client(LOOPBACK, &header, false, true).address, "fd7a::1");
    }

    #[test]
    fn marking_replaces_every_forwarded_header() {
        let mut headers = HeaderMap::new();
        headers.append(FORWARDED_FOR, HeaderValue::from_static("6.6.6.6"));
        headers.append(FORWARDED_FOR, HeaderValue::from_static("7.7.7.7"));
        headers.append(FORWARDED_PROTO, HeaderValue::from_static("https"));
        expect("192.168.1.5", false).mark(&mut headers);
        let all: Vec<_> = headers.get_all(FORWARDED_FOR).iter().collect();
        assert_eq!(all, ["192.168.1.5"]);
        assert_eq!(
            headers.get_all(FORWARDED_PROTO).iter().collect::<Vec<_>>(),
            ["http"]
        );
        expect("100.64.0.9", true).mark(&mut headers);
        assert_eq!(headers.get(FORWARDED_PROTO).unwrap(), "https");
    }
}
