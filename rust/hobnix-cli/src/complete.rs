//! `hobnix complete <typed words...>`: the words that can come next, as `hs sys complete` prints them (shell completion).
//!
//! The candidates come from the registry rows (core rows only, like `hobnix registry`). A candidate that is a value (`<share>`, `<pool>`,
//! ...) is replaced by the list of those values. That list is read from the 30 second cache of scripts/lib/hs.sh (`HS_COMPLETE_DIR`);
//! asking the system for it (zpool, incus, wbinfo) is not ported yet, so a value list whose cache is missing or old is `Missing`
//! (exit 2) and nothing is printed for it. The order is byte order, as `LC_ALL=C sort -u` gives.

use crate::registry::{self, Row};
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, Error, Result};
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

/// How long a cached list of values is used (`cached` of scripts/lib/hs.sh).
const CACHE_LIFE: Duration = Duration::from_secs(30);

/// The cache file of a value placeholder, `None` for one that has no list (it prints nothing).
fn cache_name(placeholder: &str) -> Option<&'static str> {
    match placeholder {
        "<share>" => Some("shares"),
        "<pool>" => Some("pools"),
        "<ct>" => Some("cts"),
        "<user>" => Some("users"),
        "<group>" => Some("groups"),
        "<disk>" => Some("disks"),
        _ => None,
    }
}

/// The words (or `<values>`) that can follow `typed`, sorted and without repeats.
pub(crate) fn candidates(rows: &[Row], typed: &[String]) -> BTreeSet<String> {
    let mut literal = BTreeSet::new();
    let mut values = BTreeSet::new();
    for row in rows {
        let words: Vec<&str> = row.path.split(' ').filter(|w| !w.is_empty()).collect();
        let Some(next) = words.get(typed.len()) else {
            continue;
        };
        // system commands only show once `sys` was typed
        if row.kind == "sys" && typed.first().map(String::as_str) != Some("sys") {
            continue;
        }
        let mut all_literal = true;
        let mut matches = true;
        for (word, typed_word) in words.iter().zip(typed) {
            if word.starts_with('<') {
                all_literal = false;
            } else if word != typed_word {
                matches = false;
                break;
            }
        }
        if !matches {
            continue;
        }
        let target = if all_literal {
            &mut literal
        } else {
            &mut values
        };
        target.insert((*next).to_string());
    }
    let mut out = literal;
    // a word typed as a value must not hide what the literal paths offer, but with no literal ones the values are all there is;
    // after the first word both can follow (`hs share <TAB>` = add, repair and the shares)
    if out.is_empty() || typed.len() == 1 {
        out.extend(values);
    }
    if typed.is_empty() {
        out.extend(["help".to_string(), "sys".to_string()]);
    }
    out
}

fn cached_values(config: &Config, placeholder: &str) -> Result<String> {
    let Some(name) = cache_name(placeholder) else {
        return Ok(String::new());
    };
    let path = config.complete_dir().join(name);
    let fresh = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age < CACHE_LIFE);
    if !fresh {
        return Err(Error::missing(format!(
            "the list of {placeholder} is not cached and asking the system for it is not ported yet"
        )));
    }
    std::fs::read_to_string(&path)
        .map_err(|error| Error::missing(format!("cannot read {}", path.display())).because(error))
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let rows = registry::load(config)?;
    let mut text = String::new();
    for candidate in candidates(&rows, args) {
        if candidate.starts_with('<') {
            text.push_str(&cached_values(config, &candidate)?);
        } else {
            text.push_str(&candidate);
            text.push('\n');
        }
    }
    crate::output::answer(&text)?;
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Row> {
        registry::parse(text).unwrap_or_default()
    }

    fn typed(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_string()).collect()
    }

    fn list(set: BTreeSet<String>) -> Vec<String> {
        set.into_iter().collect()
    }

    const REGISTRY: &str = "user\tshare add\ta.sh\t-\t-\t-\n\
user\tshare <share> rename\tb.sh\t-\t-\t-\n\
user\tshare repair\tc.sh\t-\t-\t-\n\
user\tbackup\td.sh\t-\t-\t-\n\
sys\tsys ct list\te.sh\t-\t-\t-\n";

    #[test]
    fn nothing_typed_offers_the_first_words_help_and_sys() {
        let found = list(candidates(&rows(REGISTRY), &[]));
        assert_eq!(found, ["backup", "help", "share", "sys"]);
    }

    #[test]
    fn after_one_word_literals_and_values_both_follow() {
        let found = list(candidates(&rows(REGISTRY), &typed(&["share"])));
        assert_eq!(found, ["<share>", "add", "repair"]);
    }

    #[test]
    fn a_value_typed_hides_nothing_literal_but_offers_what_follows_it() {
        let found = list(candidates(&rows(REGISTRY), &typed(&["share", "media"])));
        assert_eq!(found, ["rename"]);
    }

    #[test]
    fn system_commands_show_only_after_sys() {
        assert!(list(candidates(&rows(REGISTRY), &typed(&["ct"]))).is_empty());
        let found = list(candidates(&rows(REGISTRY), &typed(&["sys"])));
        assert_eq!(found, ["ct"]);
    }
}
