//! Which registry row a typed command is, and the arguments its script gets: `find_row`, `build_args` and `extra_guard` of
//! scripts/lib/hs.sh, with the same rules (the longest matching path wins, an earlier row wins a tie, a `<value>` matches any word).

use crate::registry::Row;

/// A row that matched the typed words.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Resolved<'a> {
    pub(crate) row: &'a Row,
    /// How many of the typed words the row's path used.
    pub(crate) consumed: usize,
    /// The words typed where the path has `<value>` words, in order.
    pub(crate) values: Vec<String>,
}

/// The row with the longest path that the start of `typed` matches. `None` when no row does.
pub(crate) fn find_row<'a>(rows: &'a [Row], typed: &[String]) -> Option<Resolved<'a>> {
    let mut best: Option<Resolved<'a>> = None;
    for row in rows {
        let words: Vec<&str> = row.path.split(' ').filter(|w| !w.is_empty()).collect();
        let longest = best.as_ref().map_or(0, |found| found.consumed);
        if words.len() > typed.len() || words.len() <= longest {
            continue;
        }
        let mut values = Vec::new();
        let mut matches = true;
        for (word, typed_word) in words.iter().zip(typed) {
            if word.starts_with('<') {
                values.push(typed_word.clone());
            } else if word != typed_word {
                matches = false;
                break;
            }
        }
        if matches {
            best = Some(Resolved {
                row,
                consumed: words.len(),
                values,
            });
        }
    }
    best
}

/// `{?--option}` or `{?--option=}` of a template: the option's name, and whether it takes the next word.
fn named_option(token: &str) -> Option<(&str, bool)> {
    let inner = token.strip_prefix("{?")?.strip_suffix('}')?;
    Some(
        inner
            .strip_suffix('=')
            .map_or((inner, false), |name| (name, true)),
    )
}

/// A token with `{1}` to `{9}` and `{rest}` inside it, as one word.
fn fill(token: &str, values: &[String], rest: &[String]) -> String {
    let mut text = token.to_string();
    for number in 1..=9_usize {
        let value = values
            .get(number.saturating_sub(1))
            .map_or("", String::as_str);
        text = text.replace(&format!("{{{number}}}"), value);
    }
    text.replace("{rest}", &rest.join(" "))
}

/// The arguments for the script: the values first, then the fixed arguments, then what was typed after the words. A fixed field with
/// `{1}`, `{2}`, ... or `{rest}` is a template instead (see `build_args` of hs.sh).
pub(crate) fn build_args(row: &Row, values: &[String], rest: &[String]) -> Vec<String> {
    let fixed: Vec<&str> = if row.args == "-" {
        Vec::new()
    } else {
        row.args.split_whitespace().collect()
    };
    if !row.args.contains('{') {
        return values
            .iter()
            .cloned()
            .chain(fixed.iter().map(|word| (*word).to_string()))
            .chain(rest.iter().cloned())
            .collect();
    }
    let mut out = Vec::new();
    for token in fixed {
        if token == "{rest}" {
            out.extend(rest.iter().cloned());
        } else if let Some((name, takes_value)) = named_option(token) {
            if let Some(at) = rest.iter().position(|word| word == name) {
                out.push(name.to_string());
                if takes_value {
                    out.push(rest.get(at.saturating_add(1)).cloned().unwrap_or_default());
                }
            }
        } else if let Some(number) = single_value(token) {
            out.push(
                values
                    .get(number.saturating_sub(1))
                    .cloned()
                    .unwrap_or_default(),
            );
        } else if token
            .split_once('{')
            .is_some_and(|(_, after)| after.contains('}'))
        {
            out.push(fill(token, values, rest));
        } else {
            out.push(token.to_string());
        }
    }
    out
}

/// `{1}` to `{9}`: the number.
fn single_value(token: &str) -> Option<usize> {
    let digit = token.strip_prefix('{')?.strip_suffix('}')?;
    match digit.as_bytes() {
        [byte @ b'1'..=b'9'] => Some(usize::from(byte.saturating_sub(b'0'))),
        _ => None,
    }
}

/// What a template without `{rest}` refuses: a typed word it has no place for. `Ok` when everything typed is taken, else the word.
///
/// # Errors
/// The first word the row does not take (the caller says "does not take", runs nothing, exits 1).
pub(crate) fn extra_guard<'a>(row: &Row, typed_after: &'a [String]) -> Result<(), &'a str> {
    if row.args.contains("{rest}") || !row.args.contains('{') {
        return Ok(());
    }
    let long = row.flags.split(',').any(|flag| flag == "long");
    let mut taken: Vec<&str> = Vec::new();
    let mut words = typed_after.iter();
    while let Some(word) = words.next() {
        if long && word == "--foreground" {
            continue;
        }
        let option_like = word.starts_with("--")
            && !word.contains(char::is_whitespace)
            && !word.contains(['{', '}', '=']);
        if option_like {
            let fixed: Vec<&str> = row.args.split(' ').collect();
            if fixed.contains(&format!("{{?{word}}}").as_str()) {
                continue;
            }
            if fixed.contains(&format!("{{?{word}=}}").as_str()) && !taken.contains(&word.as_str())
            {
                // the value after the option is taken with it, when there is one
                if words.next().is_some() {
                    taken.push(word);
                    continue;
                }
            }
        }
        return Err(word);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
