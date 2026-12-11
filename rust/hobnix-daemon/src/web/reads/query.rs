//! The query string of a read as `urllib.parse.parse_qs` reads it (without `keep_blank_values`) and `_sys` uses it: pairs split at `&`,
//! `+` is a space, a pair without `=` or with an empty value is dropped, and `fresh` is a flag that is not part of the query.

use super::unquote;

/// `unquote_plus`.
fn decode(text: &str) -> String {
    unquote(&text.replace('+', " "))
}

/// The pairs in the order sent without `fresh`, and whether `fresh` was there with a value (`?fresh=0` counts, as `bool(["0"])`).
pub(super) fn parse(query: &str) -> (Vec<(String, String)>, bool) {
    let mut fresh = false;
    let mut pairs = Vec::new();
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let name = decode(name);
        if name == "fresh" {
            fresh = true;
        } else {
            pairs.push((name, decode(value)));
        }
    }
    (pairs, fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_string(), value.to_string())
    }

    #[test]
    fn the_query_is_read_as_parse_qs_reads_it() {
        let (pairs, fresh) = parse("a=1&b=x+y&a=2&c=&d&e=%C3%A9");
        assert_eq!(
            pairs,
            [
                pair("a", "1"),
                pair("b", "x y"),
                pair("a", "2"),
                pair("e", "\u{e9}")
            ]
        );
        assert!(!fresh);
    }

    #[test]
    fn fresh_is_a_flag_for_any_value_but_an_empty_one() {
        assert_eq!(parse("fresh=1&x=2"), (vec![pair("x", "2")], true));
        assert_eq!(parse("fresh=0"), (Vec::new(), true));
        assert_eq!(parse("fresh="), (Vec::new(), false));
        assert_eq!(parse(""), (Vec::new(), false));
    }
}
