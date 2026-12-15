//! Text the way the Python of the scripts writes it, for the operations that replace a script: `json.dumps` of a text, `repr` of a float, the
//! `inline` of scripts/machine-toml.py and `str.split()` of Python (which also splits at the four separator codes 0x1c to 0x1f).

use toml::Value;

/// `str.isspace()` of Python: what Rust calls white space and the four separators of the C0 range.
pub(super) fn is_py_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// `' '.join(str(s).replace('\t', ' ').split())`: runs of white space become one space, none at the ends.
pub(super) fn clean(text: &str) -> String {
    text.replace('\t', " ")
        .split(is_py_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<&str>>()
        .join(" ")
}

/// A JSON text, as `json.dumps(text, ensure_ascii=False)` writes it: `"` and `\` and the control characters are escaped (`\n`, `\t`, `\r`,
/// `\b`, `\f`, else `\u00xx`), every other character stays.
pub(super) fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            control if control < ' ' => {
                // below 0x20 the code is two hexadecimal digits
                let code = u32::from(control);
                out.push_str("\\u00");
                out.extend(char::from_digit(code / 16, 16));
                out.extend(char::from_digit(code % 16, 16));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// `repr(float)` of Python: the shortest text that reads back as the same number; an exponent has a sign and two digits (`1e+16`, `1e-05`).
pub(super) fn float_repr(number: f64) -> String {
    if number.is_nan() {
        return "nan".to_string();
    }
    if number.is_infinite() {
        return if number < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let written = format!("{number:?}");
    let Some((mantissa, exponent)) = written.split_once('e') else {
        return written;
    };
    let (sign, digits) = exponent
        .strip_prefix('-')
        .map_or(("+", exponent), |rest| ("-", rest));
    format!("{mantissa}e{sign}{digits:0>2}")
}

/// `inline` of scripts/machine-toml.py: a value as one line of TOML (tables as `{ key = value }`, a list as `[a, b]`).
///
/// `None` for a date or time, which the script cannot write (it ends with exit code 2).
pub(super) fn inline(value: &Value) -> Option<String> {
    Some(match value {
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => float_repr(*number),
        Value::String(text) => {
            let mut written = String::new();
            quoted(text, &mut written);
            written
        }
        Value::Array(items) => {
            let parts: Option<Vec<String>> = items.iter().map(inline).collect();
            format!("[{}]", parts?.join(", "))
        }
        Value::Table(table) if table.is_empty() => "{}".to_string(),
        Value::Table(table) => {
            let mut parts = Vec::new();
            for (key, item) in table {
                let mut name = String::new();
                if is_bare(key) {
                    name.push_str(key);
                } else {
                    quoted(key, &mut name);
                }
                parts.push(format!("{name} = {}", inline(item)?));
            }
            format!("{{ {} }}", parts.join(", "))
        }
        Value::Datetime(_) => return None,
    })
}

/// `^[A-Za-z0-9_-]+$`: a key that needs no quotes.
fn is_bare(key: &str) -> bool {
    !key.is_empty()
        && key.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_float_is_written_as_python_repr_does() {
        let written: Vec<String> = [
            1.5,
            100.0,
            1e16,
            1e15,
            1e-5,
            0.0001,
            -0.0,
            0.1,
            1e22,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ]
        .iter()
        .map(|number| float_repr(*number))
        .collect();
        assert_eq!(
            written,
            [
                "1.5",
                "100.0",
                "1e+16",
                "1000000000000000.0",
                "1e-05",
                "0.0001",
                "-0.0",
                "0.1",
                "1e+22",
                "inf",
                "-inf"
            ]
        );
        assert_eq!(float_repr(f64::NAN), "nan");
    }

    #[test]
    fn white_space_is_one_space_and_python_splits_at_the_separators_too() {
        assert_eq!(clean("  a \t b\n\nc  "), "a b c");
        assert_eq!(clean("a\u{1c}b\u{a0}c\u{3000}d"), "a b c d");
        assert_eq!(clean(""), "");
    }

    #[test]
    fn inline_writes_toml_on_one_line() {
        let table: toml::Table =
            "t = { a = 1, \"b c\" = [1, 2.5, \"x\\ty\"], d = {} }\nflag = true\n"
                .parse()
                .expect("toml");
        assert_eq!(
            inline(table.get("t").expect("t")).as_deref(),
            Some("{ a = 1, \"b c\" = [1, 2.5, \"x\\ty\"], d = {} }")
        );
        assert_eq!(
            inline(table.get("flag").expect("flag")).as_deref(),
            Some("true")
        );
        let date: toml::Table = "d = 2026-01-01\n".parse().expect("toml");
        assert_eq!(inline(date.get("d").expect("d")), None);
    }

    #[test]
    fn a_text_is_quoted_as_json_with_the_letters_left_as_they_are() {
        let mut written = String::new();
        quoted("a\"b\\c\n\t\u{7}ä日", &mut written);
        assert_eq!(written, "\"a\\\"b\\\\c\\n\\t\\u0007ä日\"");
    }
}
