//! The `sys` part of the document: one path per `sys` row (ADR 0006), and the role table (ADR 0012).

use std::collections::BTreeMap;
use std::path::Path;

use hobnix_core::api::API_LEVEL;
use hobnix_core::api::allow::{Changes, CoreRead, Entry, core_reads};
use serde_json::{Map, Value, json};
use toml::Table;

use crate::check::{class_of, generic, kind_name, reads_map, role_of, url_of, validate};
use crate::rows::{self, Row};
use crate::shape::{change_lines, described, set, shape_schema, text_of};
use crate::web;

const DESCRIPTION: &str = "The `hs sys` words as an API. One path segment is one argv word. A tsv output is one row per line, \
fields separated by tabs, an empty field written -. Machine lines never change shape. Secrets go on stdin only. HS_CALLER (cli, web, \
job, timer, test) tells the script who calls. Plan and start exit 0 (allowed), 1 (refused) or 2 (something is missing). Paths under \
/api/ and the two theme files are the HTTP routes of the web interface; only those with x-hobnix-tier public are a promise. Generated \
by rust/hobnix-core/examples/openapi from scripts/lib/registry.tsv, docs/api/sys.toml and the route and allowlist tables of \
hobnix-core; never edit by hand.";

fn mime(kind: &str) -> &'static str {
    match kind {
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "bytes" => "application/octet-stream",
        _ => "text/plain",
    }
}

/// What the generator knows beside the row.
struct Context<'a> {
    root: &'a Path,
    changes: Changes,
}

impl Context<'_> {
    fn takes_stdin(&self, area: &str) -> bool {
        let entries = self.changes.areas().iter().find(|known| known.name == area);
        entries.is_some_and(|known| {
            known
                .entries
                .iter()
                .any(|entry| matches!(entry, Entry::Options(options) if options.stdin))
        })
    }
}

fn answer(description: &str) -> Value {
    json!({"description": description, "content": {"text/tab-separated-values": {"schema": {"$ref": "#/components/schemas/ChangeLines"}}}})
}

fn add_responses(op: &mut Map<String, Value>, class: &str, shape: &Table, read: Option<&CoreRead>) {
    if class == "plan" {
        op.insert(
            "responses".into(),
            json!({
            "0": answer("allowed"), "1": answer("refused; the reason line says why"),
            "2": answer("something is missing; the needs lines say what")}),
        );
        return;
    }
    if class == "start" {
        op.insert(
            "description".into(),
            json!(
                "a long change starts a job; the `unit` line names it; follow it with `jobs tail`"
            ),
        );
        op.insert("responses".into(), json!({
            "0": answer("done or started"), "1": answer("refused"), "2": answer("something is missing")}));
        return;
    }
    let kind = text_of(shape, "kind").or_else(|| {
        if class == "read" {
            read.map(|read| kind_name(read.kind))
        } else {
            Some("text")
        }
    });
    if !described(shape) {
        op.insert("x-hs-described".into(), json!(false));
    }
    if let Some(note) = shape.get("note") {
        op.insert("description".into(), json!(note));
    }
    let schema = if described(shape) {
        shape_schema(shape)
    } else if kind == Some("bytes") {
        json!({"type": "string", "format": "binary"})
    } else {
        json!({"type": "string"})
    };
    let mut content = Map::new();
    content.insert(
        mime(kind.unwrap_or("text")).into(),
        json!({"schema": schema}),
    );
    op.insert(
        "responses".into(),
        json!({
        "0": {"description": "ok", "content": content},
        "default": {"description": "failed; stderr says why, stdout may be empty"}}),
    );
}

fn add_body(
    op: &mut Map<String, Value>,
    row: &Row,
    class: &str,
    shape: &Table,
    context: &Context<'_>,
) {
    let body = |required: bool, description: &str| json!({"required": required, "content": {"text/plain": {"schema": {"type": "string"}}}, "description": description});
    if let Some(stdin) = text_of(shape, "stdin") {
        let description = if stdin == "line" {
            "one line on stdin: the secret or the document, never in argv or the environment"
        } else {
            "the bytes on stdin"
        };
        op.insert("requestBody".into(), body(true, description));
    } else if ["plan", "start"].contains(&class)
        && row
            .words
            .first()
            .is_some_and(|area| context.takes_stdin(area))
    {
        op.insert(
            "requestBody".into(),
            body(
                false,
                "one line on stdin for the entries that take it (a password, a key)",
            ),
        );
    }
}

/// `x-hs-web`: how the web interface reads the row.
fn web_form(row: &Row, read: &CoreRead, positional: bool) -> Value {
    let keep = read.words.len() + read.args;
    let shown = if positional {
        keep.min(row.words.len() - 1)
    } else {
        row.words.len()
    };
    let query: Vec<&String> = read.query.iter().map(|(name, _)| name).collect();
    let path = format!(
        "/api/sys/{}",
        row.words
            .iter()
            .take(shown)
            .cloned()
            .collect::<Vec<_>>()
            .join("/")
    );
    json!({"path": path, "kind": kind_name(read.kind), "ttl": read.ttl, "query": query})
}

fn operation(
    row: &Row,
    shape: &Table,
    hit: Option<&(&CoreRead, bool)>,
    context: &Context<'_>,
) -> Result<(&'static str, Value), String> {
    let words = row.words.join(" ");
    let class = class_of(row);
    let param = |word: &str| {
        word.strip_prefix('<')
            .map(|rest| rest.strip_suffix('>').unwrap_or(rest).to_string())
    };
    let id: Vec<String> = row
        .words
        .iter()
        .map(|word| param(word).map_or_else(|| word.clone(), |name| format!("by_{name}")))
        .collect();
    let help = if row.help.is_empty() || row.help == "-" {
        rows::script_help(context.root, &row.script)
    } else {
        row.help.clone()
    };
    let role = role_of(&words, class, shape)?;
    let mut details = json!({"words": row.words, "script": row.script, "args": row.args, "class": class, "rest": row.args.contains("{rest}")});
    if class == "start" {
        set(
            &mut details,
            "confirm",
            json!("--confirm <name>, the name the plan's confirm_name line asks for"),
        );
    }
    let mut op = Map::new();
    op.insert("operationId".into(), json!(id.join(".")));
    op.insert(
        "summary".into(),
        json!(if help.is_empty() { words.clone() } else { help }),
    );
    op.insert("x-hs-exit".into(), json!(true));
    op.insert("x-hs-role".into(), json!(role));
    op.insert("x-hs-sys".into(), details);
    if let Some((read, positional)) = hit {
        op.insert("x-hs-web".into(), web_form(row, read, *positional));
    }
    let parameters: Vec<Value> = row
        .words
        .iter()
        .filter_map(|word| param(word))
        .map(|name| json!({"name": name, "in": "path", "required": true, "schema": {"type": "string"}}))
        .collect();
    if !parameters.is_empty() {
        op.insert("parameters".into(), json!(parameters));
    }
    add_body(&mut op, row, class, shape, context);
    add_responses(&mut op, class, shape, hit.map(|(read, _)| *read));
    Ok((class, Value::Object(op)))
}

/// The document and the role table.
pub(crate) fn build(
    root: &Path,
    registry: &Path,
    shapes_file: &Path,
) -> Result<(String, String), String> {
    let text = std::fs::read_to_string(shapes_file)
        .map_err(|error| format!("{}: {error}", shapes_file.display()))?;
    let shapes: Table =
        toml::from_str(&text).map_err(|error| format!("docs/api/sys.toml: {error}"))?;
    let level = std::fs::read_to_string(root.join("scripts/lib/api-level"))
        .map_err(|error| format!("api-level: {error}"))?;
    if level.trim() != API_LEVEL.to_string() {
        return Err(format!(
            "scripts/lib/api-level says {}, hobnix-core says {API_LEVEL}",
            level.trim()
        ));
    }
    let rows = rows::all(root, registry)?;
    let reads = core_reads().map_err(|error| error.to_string())?;
    let map = reads_map(&reads);
    validate(&shapes, &rows, &map)?;
    let context = Context {
        root,
        changes: Changes::core().map_err(|error| error.to_string())?,
    };
    let empty = Table::new();
    let mut paths: BTreeMap<String, Value> = BTreeMap::new();
    let mut table = vec![
        "# Required role per `hs sys` row (ADR 0012). GENERATED by rust/hobnix-core/examples/openapi from docs/api/sys.toml: never edit by hand.".to_string(),
        "# row\trole\tclass".to_string(),
    ];
    for row in &rows {
        let words = row.words.join(" ");
        let shape = shapes
            .get(&words)
            .and_then(toml::Value::as_table)
            .unwrap_or(&empty);
        let (class, op) = operation(row, shape, map.get(&generic(&row.words)), &context)?;
        table.push(format!(
            "{words}\t{}\t{class}",
            op.get("x-hs-role")
                .and_then(Value::as_str)
                .unwrap_or_default()
        ));
        let mut item = Map::new();
        item.insert(if class == "read" { "get" } else { "post" }.into(), op);
        paths.insert(url_of(&row.words), Value::Object(item));
    }
    web::add(&mut paths, &reads, &context.changes)?;
    let document = json!({
        "openapi": "3.1.0",
        "info": {"title": "hs sys contract", "version": level.trim(), "description": DESCRIPTION},
        "servers": [{"url": "hs:sys"}],
        "paths": paths,
        "components": {"schemas": {
            "Field": {"type": "string", "description": "one tab-separated field; an empty value is written -"},
            "ChangeLines": {"type": "array", "items": {"oneOf": change_lines()}},
        }},
    });
    Ok((pretty(&document)?, format!("{}\n", table.join("\n"))))
}

/// One space per level and a final newline, as the file has always been written.
fn pretty(document: &Value) -> Result<String, String> {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut writer = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(document, &mut writer).map_err(|error| error.to_string())?;
    out.push(b'\n');
    String::from_utf8(out).map_err(|error| error.to_string())
}
