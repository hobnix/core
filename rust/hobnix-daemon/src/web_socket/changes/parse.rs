//! `parse_change` of scripts/web-serve.py: the `key<TAB>value` lines of a plan or start (scripts/*-change.sh) as one object.

use hobnix_core::jobs::valid_id;
use serde_json::{Map, Value, json};

/// web-serve.py `CHANGE_LIMIT`, for the sentence of a run that did not end.
const CHANGE_SECONDS: u32 = 60;
const NO_TIME: i32 = 124;
const NOT_RUN: i32 = 127;

/// The code (scripts/lib/error-codes.tsv, layer `run`) of a run that ended without its own status line.
fn no_status_code(rc: i32) -> &'static str {
    match rc {
        NO_TIME => "run.timeout",
        NOT_RUN | 126 => "run.not-found",
        // a signal: -1 here, 128+n from a shell
        code if code < 0 || (129..193).contains(&code) => "run.killed",
        _ => "run.no-status",
    }
}

fn no_status_reason(rc: i32) -> String {
    match rc {
        NO_TIME => format!(
            "The server stopped waiting after {CHANGE_SECONDS} s. A start may still be running or be partly done: check Jobs and the \
             page before you try again."
        ),
        NOT_RUN => format!("The server could not run the command (exit {rc})."),
        _ => format!("The server could not do this (exit {rc})."),
    }
}

/// Appends to the list under `key`, which is made on first use.
fn push(object: &mut Map<String, Value>, key: &str, value: Value) {
    if let Value::Array(list) = object
        .entry(key)
        .or_insert_with(|| Value::Array(Vec::new()))
    {
        list.push(value);
    }
}

/// Exactly `count` columns of `value`, the missing ones as `fill`.
fn columns(value: &str, count: usize, fill: &str) -> Value {
    let mut cells: Vec<&str> = value.split('\t').collect();
    cells.resize(count, fill);
    json!(cells)
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The answer body of a run with exit code `rc` and output `out`.
pub(super) fn parse_change(out: &str, rc: i32) -> Value {
    let start = json!({"exit": rc, "status": "", "reason": "", "heading": "", "command": "", "confirm_name": "", "long": false,
        "unit": "", "needs": [], "options": [], "steps": [], "fixes": []});
    // the literal above is an object
    let Value::Object(mut d) = start else {
        return Value::Null;
    };
    for line in out.lines() {
        let (key, v) = line.split_once('\t').unwrap_or((line, ""));
        one_line(&mut d, key, v);
    }
    let no_status = text(&d, "status").is_empty();
    if no_status {
        let status = if rc == 0 { "ok" } else { "refused" };
        d.insert("status".to_owned(), json!(status));
    }
    if text(&d, "status") == "refused" && text(&d, "reason").is_empty() {
        d.insert("reason".to_owned(), json!(no_status_reason(rc)));
    }
    if no_status && rc != 0 {
        d.entry("code").or_insert_with(|| json!(no_status_code(rc)));
    }
    Value::Object(d)
}

fn one_line(d: &mut Map<String, Value>, key: &str, v: &str) {
    let cells = || v.split('\t').collect::<Vec<_>>();
    let set = |object: &mut Map<String, Value>, value: Value| {
        object.insert(key.to_owned(), value);
    };
    match key {
        "step" | "note" | "warn" | "danger" | "section" | "text" => {
            push(d, "steps", json!([key, v]));
        }
        // name, repo, version, tag: the start sends the tag of the plan that was shown
        "blueprint" => {
            if let [_, _, _, tag] = cells().as_slice() {
                d.insert("tag".to_owned(), json!(tag));
            }
        }
        // n, part, name, state, text: what the job does is a step, what it leaves alone a note
        "part" => {
            if let [_, _, _, state, words] = cells().as_slice() {
                let kind = if matches!(*state, "set" | "install" | "enable") {
                    "step"
                } else {
                    "note"
                };
                push(d, "steps", json!([kind, words]));
            }
        }
        "finding" => push(d, "findings", json!(v.splitn(3, '\t').collect::<Vec<_>>())),
        "fix" => push(d, "fixes", json!(v)),
        "needs" => push(d, "needs", json!(v)),
        "package" | "kind" | "repo" | "version" | "tag" | "seen" | "commit" | "title"
        | "description" | "id" | "status" | "reason" | "heading" | "command" | "unit" | "file"
        | "color" | "seed" | "size" => set(d, json!(v)),
        "creates" => push(d, "creates", json!(v)),
        "need" => push(d, "needl", columns(v, 4, "")),
        "ask" => push(d, "asks", columns(v, 7, "-")),
        "jobstep" => {
            let (name, words) = v.split_once('\t').unwrap_or((v, ""));
            push(d, "jobsteps", json!([name, words]));
        }
        "option" => push(d, "options", json!(v)),
        "long" | "parity" => set(d, json!(v == "yes")),
        "files" | "folders" | "bytes" | "free_after" | "conflicts" => {
            if v.bytes().all(|b| b.is_ascii_digit())
                && let Ok(number) = v.parse::<u64>()
            {
                set(d, json!(number));
            }
        }
        "conflict" => push(d, "conflict_rows", json!(cells())),
        "confirm_name" => {
            // several names to type (a blueprint plan); only then the list exists
            let first = text(d, key).to_owned();
            if !first.is_empty() && v != first {
                d.entry("confirm_names").or_insert_with(|| json!([first]));
                push(d, "confirm_names", json!(v));
            }
            set(d, json!(v));
        }
        "code" if !v.is_empty() => set(d, json!(v)),
        // the job record of an interactive recipe run (ADR 0018): the page follows it
        "job" if valid_id(v) => set(d, json!(v)),
        "secret" => secret(d, v),
        _ => {}
    }
}

/// What the other side types (peer-change.sh): only the names the page knows.
fn secret(d: &mut Map<String, Value>, v: &str) {
    let (name, value) = v.split_once('\t').unwrap_or((v, ""));
    let known = [
        "login",
        "domain",
        "host",
        "password",
        "token",
        "code",
        "address",
        "expires_in",
    ];
    if known.contains(&name)
        && let Value::Object(secrets) = d.entry("secret").or_insert_with(|| json!({}))
    {
        secrets.insert(name.to_owned(), json!(value));
    }
}
