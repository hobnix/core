//! A JSON value as Python's `json.dumps` writes it (ASCII only, `", "` and `": "`, the order of the keys as they came). The answers of
//! the session operations carry the body of the daemon, which hobnix-web writes byte for byte as `web-serve.py` does.

use super::hello::string;
use serde_json::Value;

/// `json.dumps(value)`.
pub(crate) fn value(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

fn write(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                write(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (at, (key, item)) in map.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                string(out, key);
                out.push_str(": ");
                write(out, item);
            }
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_bytes_are_those_of_json_dumps() {
        let body = json!({"user": "al\u{e9}", "ok": true, "rows": [1, null, {"a": "x\ty"}], "role": "admin"});
        assert_eq!(
            value(&body),
            r#"{"user": "al@u00e9", "ok": true, "rows": [1, null, {"a": "x\ty"}], "role": "admin"}"#
                .replace("@u", "\u{5c}u")
        );
        assert_eq!(value(&json!({})), "{}");
        assert_eq!(
            value(&json!("\u{1f600}")),
            "\"@ud83d@ude00\"".replace('@', "\u{5c}")
        );
    }
}
