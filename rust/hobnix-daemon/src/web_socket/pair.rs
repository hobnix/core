//! The door of the code pairing (#1433 step 3, `_pair_door` of scripts/web-serve.py): `POST /api/remote/claim` and `/api/remote/push`.
//! No session: the code is the credential, and the door answers servers of the same network only. The body goes to
//! `hs sys remote claim|accept --source <address>` on its input as it came (it is the associated data of the sealed box). Every refusal
//! has one shape, `{"v": 1, "error": "code.unknown|code.rate|code.unavailable"}`, and nothing about the code or the answer is logged.

use hobnix_core::Secret;
use hobnix_core::api::socket::{ChangeOutcome, PairRequest};
use hobnix_core::system::{Host, SysChange};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The answer of a refusal.
fn refusal(code: u16, error: &str) -> ChangeOutcome {
    ChangeOutcome::Answer {
        code,
        body: json!({"v": 1, "error": error}),
    }
}

/// True for the addresses of the home network and Tailscale: loopback, RFC 1918, link-local, IPv6 ULA, the tailnet. An explicit list: the
/// ranges that Python's `is_private` adds (Teredo, `64:ff9b:1::/48`, ...) are no home network.
pub fn is_home_network(address: &str) -> bool {
    let text = address.split('%').next().unwrap_or_default();
    match text.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => private_v4(v4),
        Ok(IpAddr::V6(v6)) => v6
            .to_ipv4_mapped()
            .map_or_else(|| private_v6(v6), private_v4),
        Err(_) => false,
    }
}

fn private_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 127
        || first == 10
        || (first == 172 && (16..=31).contains(&second))
        || (first == 192 && second == 168)
        || (first == 169 && second == 254)
        || (first == 100 && (64..=127).contains(&second))
}

fn private_v6(address: Ipv6Addr) -> bool {
    let segments = address.segments();
    let first = segments.first().copied().unwrap_or_default();
    address == Ipv6Addr::LOCALHOST
        || (first & 0xffc0) == 0xfe80
        || (first & 0xfe00) == 0xfc00
        || segments.get(..3) == Some(&[0xfd7a, 0x115c, 0xa1e0][..])
}

/// The door.
#[derive(Debug)]
pub struct Pair {
    host: Host,
}

impl Pair {
    /// A door that runs `hs sys remote` through `host`.
    pub fn new(host: Host) -> Pair {
        Pair { host }
    }

    /// The answer to a claim or a push.
    pub fn answer(&self, request: &PairRequest) -> ChangeOutcome {
        let Some(body) = request
            .body
            .as_ref()
            .filter(|_| is_home_network(&request.client))
        else {
            return refusal(404, "code.unknown");
        };
        let word = if request.accept { "accept" } else { "claim" };
        let argv = ["remote", word, "--source", request.client.as_str()].map(str::to_owned);
        let input = Secret::new(body.clone());
        let (code, output) = self.host.scripts().sys_change(&SysChange {
            argv: &argv,
            actor: "",
            request: None,
            stdin: Some(&input),
        });
        let Ok(parsed) = serde_json::from_str::<Value>(&output) else {
            return refusal(503, "code.unavailable");
        };
        if code == 0 {
            return ChangeOutcome::Answer {
                code: 200,
                body: parsed,
            };
        }
        match parsed.get("error").and_then(Value::as_str) {
            Some("code.unknown") => refusal(404, "code.unknown"),
            Some("code.rate") => refusal(429, "code.rate"),
            _ => refusal(503, "code.unavailable"),
        }
    }
}

#[cfg(test)]
mod tests;
