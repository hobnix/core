//! The HTTP routes of the document: the route table and one `GET /api/sys/...` per entry of the read allowlist, each with its tier
//! (ADR 0037 rule 20, ADR 0039 rules 1, 2, 10 and 15). Every path item carries its own server, the web interface.

use std::collections::BTreeMap;

use hobnix_core::api::allow::{Changes, CoreRead};
use hobnix_core::api::{Method, Route, Tier, UNKNOWN_FIELD, routes};
use serde_json::{Map, Value, json};

/// The level at which the public reads of the allowlist became a promise.
const READS_SINCE: u32 = 12;

fn operation_id(method: &str, path: &str) -> String {
    let words: Vec<&str> = path
        .split(['/', '{', '}'])
        .filter(|part| !part.is_empty())
        .collect();
    format!("http.{method}.{}", words.join("."))
}

fn tiered(
    method: &str,
    path: &str,
    tier: Tier,
    since: Option<u32>,
    summary: &str,
) -> Map<String, Value> {
    let mut op = Map::new();
    op.insert("operationId".into(), json!(operation_id(method, path)));
    op.insert("summary".into(), json!(summary));
    op.insert("x-hobnix-tier".into(), json!(tier));
    if let Some(level) = since {
        op.insert("x-hobnix-since".into(), json!(level));
    }
    let parameters: Vec<Value> = path
        .split('/')
        .filter_map(|part| part.strip_prefix('{')?.strip_suffix('}'))
        .map(|name| json!({"name": name, "in": "path", "required": true, "schema": {"type": "string"}}))
        .collect();
    if !parameters.is_empty() {
        op.insert("parameters".into(), json!(parameters));
    }
    op.insert("responses".into(), json!({"200": {"description": "ok"}}));
    op
}

/// The body of a plan or a start: strict (ADR 0039 rule 7).
fn change_request() -> Value {
    json!({"required": true, "content": {"application/json": {"schema": {
        "type": "object", "additionalProperties": false, "required": ["area", "args"],
        "properties": {
            "area": {"type": "string"}, "args": {"type": "array", "items": {"type": "string"}}, "confirm": {"type": "string"},
            "stdin": {"type": "string"}, "selection": {"type": "array", "items": {"type": "string"}}, "document": {}}}}}})
}

/// The answer of a plan or a start: open, more fields may come (ADR 0039 rules 6 and 8).
fn change_answer() -> Value {
    let error = json!({"type": "object", "required": ["error"], "properties": {"error": {"type": "string"}, "code": {"type": "string"}}});
    let outcome = json!({"type": "object", "required": ["exit", "status", "reason"], "properties": {
        "exit": {"type": "integer"}, "status": {"type": "string"}, "reason": {"type": "string"}, "code": {"type": "string"},
        "unit": {"type": "string"}, "confirm_name": {"type": "string"}, "long": {"type": "boolean"}}});
    json!({
        "200": {"description": "what the change script answered", "content": {"application/json": {"schema": outcome}}},
        "400": {"description": format!("not allowed, or a field the server does not know ({UNKNOWN_FIELD})"), "content": {"application/json": {"schema": error}}}})
}

fn route_operation(route: &Route, changes: &Changes) -> Value {
    let method = if route.method == Method::Get {
        "get"
    } else {
        "post"
    };
    let mut op = tiered(method, &route.path, route.tier, route.since, &route.summary);
    if ["/api/plan", "/api/start"].contains(&route.path.as_str()) {
        let areas: Map<String, Value> = changes
            .areas()
            .iter()
            .map(|area| (area.name.clone(), json!(area.tier)))
            .collect();
        op.insert("x-hobnix-areas".into(), Value::Object(areas));
        op.insert("requestBody".into(), change_request());
        op.insert("responses".into(), change_answer());
    }
    if route.path == "/api/start" {
        op.insert("parameters".into(), json!([{"name": "Idempotency-Key", "in": "header", "required": false,
            "description": "the request id: the same key with the same input answers the first answer again",
            "schema": {"type": "string", "pattern": "^[A-Za-z0-9_-]{16,64}$"}}]));
    }
    if route.path == "/api/events" {
        op.insert("parameters".into(), json!([
            {"name": "Last-Event-ID", "in": "header", "required": false, "schema": {"type": "integer"}},
            {"name": "after", "in": "query", "required": false, "description": "as Last-Event-ID, which wins", "schema": {"type": "integer"}}]));
        op.insert("x-hobnix-frames".into(), json!({
            "domain": ["id", "time", "source", "kind", "subject", "level", "text", "payload", "v"], "resync": [], "beat": []}));
        op.insert(
            "responses".into(),
            json!({"200": {"description": "the stream", "content": {"text/event-stream": {}}}}),
        );
    }
    Value::Object(op)
}

fn put(
    paths: &mut BTreeMap<String, Value>,
    path: &str,
    method: &str,
    op: Value,
) -> Result<(), String> {
    let item = paths
        .entry(path.to_string())
        .or_insert_with(|| json!({"servers": [{"url": "/"}]}));
    let item = item
        .as_object_mut()
        .ok_or_else(|| format!("{path}: not a path item"))?;
    if item.insert(method.to_string(), op).is_some() {
        return Err(format!("{path}: two {method} operations"));
    }
    Ok(())
}

/// Add the routes to `paths`.
pub(crate) fn add(
    paths: &mut BTreeMap<String, Value>,
    reads: &[CoreRead],
    changes: &Changes,
) -> Result<(), String> {
    for route in routes().map_err(|error| error.to_string())? {
        let method = if route.method == Method::Get {
            "get"
        } else {
            "post"
        };
        put(paths, &route.path, method, route_operation(&route, changes))?;
    }
    for read in reads {
        let mut path = format!("/api/sys/{}", read.words.join("/"));
        for number in 1..=read.args {
            path = format!("{path}/{{arg{number}}}");
        }
        let since = (read.tier == Tier::Public).then_some(READS_SINCE);
        let summary = format!("the read `hs sys {}`", read.words.join(" "));
        let mut op = tiered("get", &path, read.tier, since, &summary);
        let query: Vec<Value> = read
            .query
            .iter()
            .map(|(name, _)| json!({"name": name, "in": "query", "required": false, "schema": {"type": "string"}}))
            .collect();
        if !query.is_empty() {
            let mut parameters = op
                .get("parameters")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            parameters.extend(query);
            op.insert("parameters".into(), json!(parameters));
        }
        put(paths, &path, "get", Value::Object(op))?;
    }
    Ok(())
}
