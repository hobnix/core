//! The query string of a read as `urllib.parse.parse_qs` reads it (without `keep_blank_values`) and `_sys` uses it: pairs split at `&`,
//! `+` is a space, a pair without `=` or with an empty value is dropped, and `fresh` is a flag that is not part of the query.

use super::unquote;

/// `unquote_plus`.
fn decode(text: &str) -> String {
    unquote(&text.replace('+', " "))
}

/// `parse_qs` without `keep_blank_values`: the pairs in the order sent, a pair without `=` or with an empty value dropped.
pub(in crate::web) fn parse_qs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (!value.is_empty()).then(|| (decode(name), decode(value)))
        })
        .collect()
}

/// The pairs in the order sent without `fresh`, and whether `fresh` was there with a value (`?fresh=0` counts, as `bool(["0"])`).
pub(super) fn parse(query: &str) -> (Vec<(String, String)>, bool) {
    let (fresh, pairs) = parse_qs(query)
        .into_iter()
        .partition::<Vec<_>, _>(|(name, _)| name == "fresh");
    (pairs, !fresh.is_empty())
}

/// `parse_qs(query, keep_blank_values=True)`: every pair with a name, a pair without `=` or with an empty value too, in the order sent.
pub(in crate::web) fn parse_all(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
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
    fn blank_values_are_kept_when_asked_for() {
        assert_eq!(
            parse_all("topics=&sid=a+b&x&&y=%C3%A9"),
            [
                pair("topics", ""),
                pair("sid", "a b"),
                pair("x", ""),
                pair("y", "\u{e9}")
            ]
        );
        assert!(parse_all("").is_empty());
    }

    #[test]
    fn fresh_is_a_flag_for_any_value_but_an_empty_one() {
        assert_eq!(parse("fresh=1&x=2"), (vec![pair("x", "2")], true));
        assert_eq!(parse("fresh=0"), (Vec::new(), true));
        assert_eq!(parse("fresh="), (Vec::new(), false));
        assert_eq!(parse(""), (Vec::new(), false));
    }
}
