//! `Reads._shape` of web-serve.py: what a run of `hs sys` becomes as an HTTP answer.

use hobnix_core::api::allow::Kind;
use serde_json::{Value, json};

/// web-serve.py `RC_TIMEOUT`.
const RC_TIMEOUT: i32 = 124;

/// The status and JSON body for the exit code `rc` and output `out` of a read of `kind`.
pub(super) fn shape(kind: Kind, rc: i32, out: &str) -> (u16, Value) {
    if rc == RC_TIMEOUT && out.trim().is_empty() {
        return (
            502,
            json!({"error": "The server stopped waiting for this answer (time limit).", "rc": rc}),
        );
    }
    if rc != 0 && out.trim().is_empty() {
        return (
            502,
            json!({"error": format!("The server could not answer this (exit {rc})."), "rc": rc}),
        );
    }
    match kind {
        Kind::Json => serde_json::from_str::<Value>(out).map_or_else(
            |_| (502, json!({"error": "The answer was not JSON.", "rc": rc})),
            |body| (200, body),
        ),
        Kind::Text => (200, json!({"text": out, "rc": rc})),
        Kind::Tsv => {
            let rows: Vec<Vec<&str>> = out
                .lines()
                .filter(|line| !line.is_empty())
                .map(|line| line.split('\t').collect())
                .collect();
            (200, json!({"rows": rows, "rc": rc}))
        }
    }
}
