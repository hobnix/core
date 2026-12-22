//! `hobnix token-store create|validate|list|find|revoke`: the writer of the API token file that scripts/token.sh and scripts/token-change.sh
//! call (#1430 step 2, ADR 0037 rule 13). The options, lines, sentences and exit codes of the `token_store.py` CLI it replaces:
//! ```text
//!   create --name N --owner U --realm domain|local --role R [--days D] [--cap R]   one line: token<TAB>token<TAB>id<TAB>expires
//!   validate <the same options>        exit 0 when create would be allowed, else the reason on stderr (writes nothing)
//!   list [--owner U]                   id, name, owner, realm, role, created, expires, state (active|expired); one per line
//!   find <name>                        the list line of one token, exit 1 when there is none
//!   revoke <name> [--owner U]          exit 0 revoked, 1 no such token
//! ```
//! The token goes to stdout only; a refusal is its sentence alone on stderr, exit 1; wrong words are a usage line, exit 2.

use crate::output;
use hobnix_core::auth::token::DEFAULT_DAYS;
use hobnix_core::auth::{NewToken, TokenStore, list_line};
use hobnix_core::pair::OsRandom;
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// The exit code of words that are not a call (argparse's).
const EXIT_USAGE: u8 = 2;
const USAGE: &str = "usage: hobnix token-store create|validate --name N --owner U --realm domain|local --role R [--days D] [--cap R] \
                     | list [--owner U] | find <name> | revoke <name> [--owner U]";

/// The words of a call: at most one name, and options with a value.
struct Words<'a> {
    name: Option<&'a str>,
    options: BTreeMap<&'a str, &'a str>,
}

impl<'a> Words<'a> {
    /// `named`: one name must come first; `allowed`: the options that may follow, each once.
    fn parse(args: &'a [String], named: bool, allowed: &[&str]) -> Option<Words<'a>> {
        let (name, mut rest) = if named {
            let (first, rest) = args.split_first()?;
            (Some(first.as_str()).filter(|n| !n.starts_with("--")), rest)
        } else {
            (None, args)
        };
        if named && name.is_none() {
            return None;
        }
        let mut options = BTreeMap::new();
        while let [option, value, more @ ..] = rest {
            let key = option
                .strip_prefix("--")
                .filter(|key| allowed.contains(key))?;
            options
                .insert(key, value.as_str())
                .is_none()
                .then_some(())?;
            rest = more;
        }
        rest.is_empty().then_some(Words { name, options })
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        self.options.get(key).copied()
    }
}

fn now() -> Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .ok_or_else(|| Error::failed("the clock is before 1970"))
}

/// `--days`: a whole number; one too long for the type is out of range, not a wrong word.
fn days(text: Option<&str>) -> Option<i64> {
    let Some(text) = text else {
        return Some(DEFAULT_DAYS);
    };
    text.parse().ok().or_else(|| {
        let digits = text.strip_prefix('-').unwrap_or(text);
        (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(i64::MAX)
    })
}

fn request<'a>(words: &Words<'a>) -> Option<NewToken<'a>> {
    Some(NewToken {
        name: words.get("name")?,
        owner: words.get("owner")?,
        realm: words.get("realm")?,
        role: words.get("role")?,
        days: days(words.get("days"))?,
        cap: words.get("cap"),
    })
}

const REQUEST_OPTIONS: [&str; 6] = ["name", "owner", "realm", "role", "days", "cap"];

/// The answer of a refusal: its sentence alone, as `token_store.py` wrote it.
fn refused(error: &Error) -> u8 {
    output::exit_with(output::error_line(error.message()), EXIT_REFUSED)
}

fn usage() -> u8 {
    output::exit_with(output::error_line(USAGE), EXIT_USAGE)
}

/// `hobnix token-store <word> ...`.
pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let store = TokenStore::new(config.token_file_path());
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("create") => create(&store, rest),
        Some("validate") => Ok(validate(&store, rest)),
        Some("list") => list(&store, rest),
        Some("sys-list") => sys_list(&store, rest),
        Some("find") => find(&store, rest),
        Some("revoke") => Ok(revoke(&store, rest)),
        _ => Ok(usage()),
    }
}

fn create(store: &TokenStore, args: &[String]) -> Result<u8> {
    let Some(asked) = Words::parse(args, false, &REQUEST_OPTIONS)
        .as_ref()
        .and_then(request)
    else {
        return Ok(usage());
    };
    match store.create(&asked, now()?, &mut OsRandom) {
        Ok(made) => {
            let line = format!(
                "token\t{}\t{}\t{}\n",
                made.token.expose(),
                made.record.id,
                made.record.expires
            );
            output::answer(&line)?;
            Ok(EXIT_OK)
        }
        Err(error) => Ok(refused(&error)),
    }
}

fn validate(store: &TokenStore, args: &[String]) -> u8 {
    let Some(asked) = Words::parse(args, false, &REQUEST_OPTIONS)
        .as_ref()
        .and_then(request)
    else {
        return usage();
    };
    match store.check(&asked) {
        Ok(()) => EXIT_OK,
        Err(error) => refused(&error),
    }
}

fn list(store: &TokenStore, args: &[String]) -> Result<u8> {
    let Some(words) = Words::parse(args, false, &["owner"]) else {
        return Ok(usage());
    };
    let owner = words.get("owner");
    let now = now()?;
    let mut rows = store.rows();
    rows.sort_by_key(|row| row.created);
    let lines: String = rows
        .iter()
        .filter(|row| owner.is_none_or(|who| row.owner == who))
        .map(|row| list_line(row, now) + "\n")
        .collect();
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

/// `hs sys token list [--owner U]`, the words as scripts/token.sh `--list` reads them: only a first word `--owner` counts, with its value (a
/// missing or empty one lists every token); anything else after the list is ignored.
fn sys_list(store: &TokenStore, args: &[String]) -> Result<u8> {
    let owner = match args {
        [option, value, ..] if option == "--owner" => value.as_str(),
        _ => "",
    };
    if owner.is_empty() {
        list(store, &[])
    } else {
        list(store, &["--owner".to_string(), owner.to_string()])
    }
}

fn find(store: &TokenStore, args: &[String]) -> Result<u8> {
    let Some(name) = Words::parse(args, true, &[]).and_then(|words| words.name) else {
        return Ok(usage());
    };
    let Some(row) = store.by_name(name) else {
        return Ok(EXIT_REFUSED);
    };
    output::answer(&(list_line(&row, now()?) + "\n"))?;
    Ok(EXIT_OK)
}

fn revoke(store: &TokenStore, args: &[String]) -> u8 {
    let Some(words) = Words::parse(args, true, &["owner"]) else {
        return usage();
    };
    let Some(name) = words.name else {
        return usage();
    };
    match store.revoke(name, words.get("owner")) {
        Ok(true) => EXIT_OK,
        Ok(false) => EXIT_REFUSED,
        Err(error) => refused(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn the_words_of_a_request() {
        let args = words(&[
            "--name", "ci", "--owner", "anna", "--realm", "domain", "--role", "viewer",
        ]);
        let parsed = Words::parse(&args, false, &REQUEST_OPTIONS).expect("words");
        let asked = request(&parsed).expect("a request");
        assert_eq!((asked.name, asked.days, asked.cap), ("ci", 90, None));
        let missing = words(&["--name", "ci"]);
        assert!(
            Words::parse(&missing, false, &REQUEST_OPTIONS)
                .as_ref()
                .and_then(request)
                .is_none()
        );
        assert!(Words::parse(&words(&["--bogus", "x"]), false, &REQUEST_OPTIONS).is_none());
        assert!(
            Words::parse(
                &words(&["--name", "a", "--name", "b"]),
                false,
                &REQUEST_OPTIONS
            )
            .is_none()
        );
        assert!(Words::parse(&words(&["--name"]), false, &REQUEST_OPTIONS).is_none());
    }

    #[test]
    fn a_name_comes_first() {
        let args = words(&["dash", "--owner", "anna"]);
        let parsed = Words::parse(&args, true, &["owner"]).expect("words");
        assert_eq!(
            (parsed.name, parsed.get("owner")),
            (Some("dash"), Some("anna"))
        );
        assert!(Words::parse(&words(&["--owner", "anna"]), true, &["owner"]).is_none());
        assert!(Words::parse(&words(&[]), true, &[]).is_none());
        assert!(Words::parse(&words(&["a", "b"]), true, &[]).is_none());
    }

    #[test]
    fn days_are_a_whole_number() {
        assert_eq!(days(None), Some(90));
        assert_eq!(days(Some("30")), Some(30));
        assert_eq!(days(Some("-1")), Some(-1));
        assert_eq!(days(Some("99999999999999999999999")), Some(i64::MAX));
        assert_eq!(days(Some("ten")), None);
        assert_eq!(days(Some("")), None);
    }
}
