//! `gateway certs`: what Traefik serves for each host served directly, as `host state until`. The key store is never read.

use super::row;
use super::server::Server;

/// `host TAB staging|default|none|ok TAB until`.
pub(super) struct Certificate {
    pub(super) host: String,
    pub(super) state: &'static str,
    pub(super) until: String,
}

/// The hosts whose modes include `direct`.
pub(super) fn direct_hosts(server: &Server<'_>) -> Vec<String> {
    server
        .files
        .public_hosts()
        .into_iter()
        .filter(|public| public.mode.split(',').any(|mode| mode == "direct"))
        .map(|public| public.host)
        .collect()
}

/// One per directly served host, while there is a public https port.
pub(super) fn all(server: &Server<'_>) -> Vec<Certificate> {
    let port = server.public_port("https");
    if port == "0" {
        return Vec::new();
    }
    direct_hosts(server)
        .into_iter()
        .map(|host| {
            let answer = server.host.gateway().certificate(&port, &host);
            let field = |key: &str| {
                let value = answer.lines().find_map(|line| line.strip_prefix(key));
                value.unwrap_or("")
            };
            let issuer = field("issuer=");
            let state = if issuer.is_empty() {
                "none"
            } else if issuer.contains("TRAEFIK DEFAULT CERT") {
                "default"
            } else if issuer.contains("STAGING") {
                "staging"
            } else {
                "ok"
            };
            let until = field("notAfter=");
            Certificate {
                until: if until.is_empty() { "-" } else { until }.to_string(),
                host,
                state,
            }
        })
        .collect()
}

pub(super) fn lines(server: &Server<'_>) -> String {
    let mut lines = String::new();
    for certificate in all(server) {
        let fields = [&certificate.host, certificate.state, &certificate.until];
        row(&mut lines, &fields);
    }
    lines
}
