//! The value of one stat in the JSON a service answers, formatted (`cmd_stat_value` of scripts/services.py).

use serde_json::Value;

/// None when the answer does not fit the stat.
pub(super) fn of(body: &str, stat: &toml::Value) -> Option<String> {
    let text = |key: &str| stat.get(key).and_then(toml::Value::as_str);
    let answer: Value = serde_json::from_str(body).ok()?;
    let found = at(&answer, text("pointer").unwrap_or(""))?;
    let format = text("format").unwrap_or("int");
    let counted;
    let found = if text("reduce") == Some("count") {
        let items = found.as_array()?.iter();
        let kept = items.filter(|item| {
            text("where").is_none_or(|pointer| at(item, pointer).is_some_and(counts))
        });
        counted = Value::from(kept.count());
        &counted
    } else {
        found
    };
    if format == "text" {
        let words = match found {
            Value::String(words) => words.clone(),
            Value::Number(number) => number.to_string(),
            Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => return None,
        };
        let clean: String = words
            .chars()
            .map(|letter| {
                if letter.is_ascii_control() {
                    ' '
                } else {
                    letter
                }
            })
            .collect();
        let short: String = clean.trim().chars().take(24).collect();
        return (!short.is_empty()).then_some(short);
    }
    let number = found.as_f64()?;
    Some(if format == "int" {
        match found.as_i64() {
            Some(whole) => whole.to_string(),
            // adding zero turns -0 into 0, as `int()` gives it
            None => format!("{:.0}", number.trunc() + 0.0),
        }
    } else {
        format!("{number:.1}")
    })
}

/// RFC 6901.
fn at<'a>(document: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() {
        Some(document)
    } else {
        document.pointer(pointer)
    }
}

/// Python's `not in (None, False, '')`: a zero equals False.
fn counts(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::Bool(true) | Value::Array(_) | Value::Object(_) => true,
    }
}
