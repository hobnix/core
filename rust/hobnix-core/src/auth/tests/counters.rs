//! Throttle, token limiter and owner roles against the recorded runs of the Python classes, the clock moved by the vectors.

use super::{list, text, vectors};
use crate::auth::{OwnerRoleCache, Resolver, Role, Throttle, TokenLimiter, Verdict};
use serde_json::Value;

fn at(op: &Value) -> f64 {
    op["at"].as_f64().expect("at")
}

fn keys(op: &Value) -> Vec<&str> {
    list(op, "keys").iter().map(text).collect()
}

/// The (time, key) pairs of a `failed_many` op: `prefix` + index (zero-padded to `digits`), at `from` + index * `step`.
fn many(op: &Value) -> Vec<(f64, String)> {
    let prefix = text(&op["prefix"]);
    let width = usize::try_from(op["digits"].as_u64().expect("digits")).expect("width");
    let count = u32::try_from(op["count"].as_u64().expect("count")).expect("count");
    let (from, step) = (
        op["from"].as_f64().expect("from"),
        op["step"].as_f64().expect("step"),
    );
    (0..count)
        .map(|i| (from + f64::from(i) * step, format!("{prefix}{i:0width$}")))
        .collect()
}

#[test]
fn throttle_runs_as_python() {
    let fixture = vectors();
    let mut th = Throttle::new();
    for op in list(&fixture, "throttle") {
        match text(&op["op"]) {
            "failed" => th.failed(at(op), &keys(op)),
            "ok" => th.ok(&keys(op)),
            "wait" => assert_eq!(
                th.wait(at(op), &keys(op)),
                op["want"].as_u64().unwrap(),
                "{op}"
            ),
            "slow" => {
                let got = th.slow(at(op), text(&op["key"]), op["delay"].as_f64().unwrap());
                assert!(
                    (got - op["want"].as_f64().unwrap()).abs() < 1e-9,
                    "{op}: {got}"
                );
            }
            "keys" => assert_eq!(
                u64::try_from(th.len()).unwrap(),
                op["want"].as_u64().unwrap(),
                "{op}"
            ),
            "failed_many" => {
                for (now, key) in many(op) {
                    th.failed(now, &[&key]);
                }
            }
            other => panic!("unknown op {other}"),
        }
    }
    th.clear();
    assert!(th.is_empty());
}

#[test]
fn limiter_runs_as_python() {
    let fixture = vectors();
    let mut lim = TokenLimiter::new();
    for op in list(&fixture, "limiter") {
        match text(&op["op"]) {
            "failed" => lim.failed(at(op), text(&op["id"])),
            "ok" => lim.ok(text(&op["id"])),
            "locked" => assert_eq!(
                lim.locked(at(op), text(&op["id"])),
                op["want"].as_u64().unwrap(),
                "{op}"
            ),
            "failed_many" => {
                for (now, id) in many(op) {
                    lim.failed(now, &id);
                }
            }
            other => panic!("unknown op {other}"),
        }
    }
    lim.failed(5000.0, "EEEEEEEE");
    lim.clear();
    assert_eq!(lim.locked(5000.0, "AAAAAAAA"), 0);
}

/// A directory that answers what the script says and records whether it was asked.
struct Script {
    now: Verdict,
    asked: bool,
}

impl Resolver for Script {
    fn resolve(&mut self, _owner: &str, _realm: &str) -> Verdict {
        self.asked = true;
        self.now
    }
}

#[test]
fn owner_roles_as_python() {
    let fixture = vectors();
    let mut cache = OwnerRoleCache::new();
    for op in list(&fixture, "owner_role") {
        let now = match text(&op["verdict"]) {
            "role" => Verdict::Role(Role::parse(text(&op["role"])).unwrap()),
            "gone" => Verdict::Gone,
            "down" => Verdict::Down,
            other => panic!("unknown verdict {other}"),
        };
        let mut script = Script { now, asked: false };
        let got = cache.owner_role(at(op), text(&op["owner"]), "domain", &mut script);
        assert_eq!(got.map(Role::word), op["want"].as_str(), "{op}");
        assert_eq!(script.asked, op["asked"].as_bool().unwrap(), "{op}");
    }
}
