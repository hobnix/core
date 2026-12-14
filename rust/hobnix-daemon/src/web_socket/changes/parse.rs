//! `parse_change` of scripts/web-serve.py: the `key<TAB>value` lines of a plan or start (scripts/*-doc.sh) as one object.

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
    let Value::Object(mut doc) = start else {
        return Value::Null;
    };
    for line in out.lines() {
        let (key, rest) = line.split_once('\t').unwrap_or((line, ""));
        one_line(&mut doc, key, rest);
    }
    let no_status = text(&doc, "status").is_empty();
    if no_status {
        let status = if rc == 0 { "ok" } else { "refused" };
        doc.insert("status".to_owned(), json!(status));
    }
    if text(&doc, "status") == "refused" && text(&doc, "reason").is_empty() {
        doc.insert("reason".to_owned(), json!(no_status_reason(rc)));
    }
    if no_status && rc != 0 {
        doc.entry("code")
            .or_insert_with(|| json!(no_status_code(rc)));
    }
    Value::Object(doc)
}

fn finding(doc: &mut Map<String, Value>, rest: &str) {
    push(
        doc,
        "findings",
        json!(rest.splitn(3, '\t').collect::<Vec<_>>()),
    );
}

fn one_line(doc: &mut Map<String, Value>, key: &str, rest: &str) {
    let cells = || rest.split('\t').collect::<Vec<_>>();
    let set = |object: &mut Map<String, Value>, value: Value| {
        object.insert(key.to_owned(), value);
    };
    match key {
        "step" | "note" | "warn" | "danger" | "section" | "text" => {
            push(doc, "steps", json!([key, rest]));
        }
        // name, repo, version, tag: the start sends the tag of the plan that was shown
        "blueprint" => {
            if let [_, _, _, tag] = cells().as_slice() {
                doc.insert("tag".to_owned(), json!(tag));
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
                push(doc, "steps", json!([kind, words]));
            }
        }
        "finding" => finding(doc, rest),
        "fix" => push(doc, "fixes", json!(rest)),
        "needs" => push(doc, "needs", json!(rest)),
        "package" | "kind" | "repo" | "version" | "tag" | "seen" | "commit" | "title"
        | "description" | "id" | "status" | "reason" | "heading" | "command" | "unit" | "file"
        | "color" | "seed" | "size" => set(doc, json!(rest)),
        "creates" => push(doc, "creates", json!(rest)),
        "need" => push(doc, "needl", columns(rest, 4, "")),
        "ask" => push(doc, "asks", columns(rest, 7, "-")),
        "jobstep" => {
            let (name, words) = rest.split_once('\t').unwrap_or((rest, ""));
            push(doc, "jobsteps", json!([name, words]));
        }
        "option" => push(doc, "options", json!(rest)),
        "long" | "parity" => set(doc, json!(rest == "yes")),
        "files" | "folders" | "bytes" | "free_after" | "conflicts" => {
            if rest.bytes().all(|byte| byte.is_ascii_digit())
                && let Ok(number) = rest.parse::<u64>()
            {
                set(doc, json!(number));
            }
        }
        "conflict" => push(doc, "conflict_rows", json!(cells())),
        "confirm_name" => {
            // several names to type (a blueprint plan); only then the list exists
            let first = text(doc, key).to_owned();
            if !first.is_empty() && rest != first {
                doc.entry("confirm_names").or_insert_with(|| json!([first]));
                push(doc, "confirm_names", json!(rest));
            }
            set(doc, json!(rest));
        }
        "code" if !rest.is_empty() => set(doc, json!(rest)),
        // the job record of an interactive recipe run (ADR 0018): the page follows it
        "job" if valid_id(rest) => set(doc, json!(rest)),
        "secret" => secret(doc, rest),
        _ => {}
    }
}

/// What the other side types (peer-doc.sh): only the names the page knows.
fn secret(doc: &mut Map<String, Value>, rest: &str) {
    let (name, value) = rest.split_once('\t').unwrap_or((rest, ""));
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
        && let Value::Object(secrets) = doc.entry("secret").or_insert_with(|| json!({}))
    {
        secrets.insert(name.to_owned(), json!(value));
    }
}
