//! Pairing of remote shares by code: `hobnix remote-codes|remote-claim|remote-accept` (the rows of `hs sys remote ...`) and the internal
//! `hobnix pair ...` that remote.sh calls. A code or a password is read from stdin and written to stdout only, never taken from an argument.

use crate::output;
use hobnix_core::pair::{self, Clock, DEFAULT_MINUTES, Inner, Kind, OsRandom, Store, SystemClock};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::Value;
use std::io::Read;

const LIMIT: u64 = 16 * 1024;

fn stdin_bytes() -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| Error::failed("cannot read standard input").because(error))?;
    if bytes.len() as u64 > LIMIT {
        return Err(Error::refused("the input is too long"));
    }
    Ok(bytes)
}

/// Standard input as `key<TAB>value` lines (a code or a password never travels in an argument).
fn stdin_fields() -> Result<Value> {
    // the error of from_utf8 holds the whole input, which may be a code or a password: only the position in it travels on
    let text = String::from_utf8(stdin_bytes()?).map_err(|error| {
        Error::refused("standard input is not text").because(error.utf8_error())
    })?;
    let mut fields = serde_json::Map::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (key, value) = line
            .split_once('\t')
            .ok_or_else(|| Error::refused("need key<TAB>value lines on standard input"))?;
        fields.insert(key.to_string(), Value::String(value.to_string()));
    }
    Ok(Value::Object(fields))
}

fn source(args: &[String]) -> Result<String> {
    match args {
        [] => Ok("-".into()),
        [flag, value] if flag == "--source" && !value.is_empty() && value.len() <= 64 => {
            Ok(value.clone())
        }
        _ => Err(Error::refused("usage: --source <address>")),
    }
}

fn store<'a>(config: &Config, clock: &'a dyn Clock) -> Store<'a> {
    Store::new(config.remote_codes_path(), clock)
}

/// `hs sys remote codes`: `share  server  expires_in`, one line per open code, `-` for an empty field.
pub(crate) fn codes(args: &[String], config: &Config) -> Result<u8> {
    if !args.is_empty() {
        return Err(Error::refused("hs sys remote codes takes no arguments"));
    }
    let clock = SystemClock;
    let lines: Vec<String> = store(config, &clock)
        .list()?
        .iter()
        .map(|code| format!("{}\t{}\t{}\n", code.share, code.server, code.expires_in))
        .collect();
    output::answer(&lines.concat())?;
    Ok(EXIT_OK)
}

fn door(args: &[String], config: &Config, accept: bool) -> Result<u8> {
    let src = source(args)?;
    let body = stdin_bytes()?;
    let clock = SystemClock;
    let st = store(config, &clock);
    config.require_scripts()?;
    let host = Host::from_config(config);
    let reply = if accept {
        pair::accept(&st, &host, &body, &src)
    } else {
        pair::claim(&st, &host, &mut OsRandom, &body, &src)
    };
    output::answer(&format!("{}\n", reply.body))?;
    Ok(if reply.error.is_none() {
        EXIT_OK
    } else {
        EXIT_REFUSED
    })
}

/// `hs sys remote claim [--source <ip>]`: the request on stdin, the answer body on stdout; exit 1 and the refusal body for a refusal.
pub(crate) fn claim(args: &[String], config: &Config) -> Result<u8> {
    door(args, config, false)
}

/// `hs sys remote accept [--source <ip>]`: the push on stdin (the reverse direction).
pub(crate) fn accept(args: &[String], config: &Config) -> Result<u8> {
    door(args, config, true)
}

fn not_a_code() -> Error {
    Error::refused("that is not a code (16 letters and digits)")
}

fn norm_from(value: &Value) -> Result<String> {
    value
        .get("code")
        .and_then(Value::as_str)
        .and_then(pair::normalize)
        .ok_or_else(not_a_code)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `hobnix pair <word>`: make | cancel | check | request | open | push (internal, called by remote.sh).
pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args.first().map(String::as_str) {
        Some("make") => make(args.get(1..).unwrap_or_default(), config),
        Some("cancel") => cancel(config),
        Some("check") => check(),
        Some("request") => request(),
        Some("open") => open(),
        Some("push") => push(),
        _ => Err(Error::refused(
            "usage: hobnix pair make|cancel|check|request|open|push",
        )),
    }?;
    Ok(EXIT_OK)
}

/// `pair make <offer|receive> <share|-> <server|-> <minutes|->`: a new code and how long it is good for.
fn make(words: &[String], config: &Config) -> Result<()> {
    let [kind, share, server, minutes] = words else {
        return Err(Error::refused(
            "usage: pair make <offer|receive> <share|-> <server|-> <minutes>",
        ));
    };
    let kind = match kind.as_str() {
        "offer" => Kind::Offer,
        "receive" => Kind::Receive,
        _ => return Err(Error::refused("the kind is offer or receive")),
    };
    let minutes = if minutes == "-" {
        DEFAULT_MINUTES
    } else {
        // the line says what is wanted; the parser has nothing to add to it
        minutes
            .parse()
            .map_err(|error| Error::refused("minutes is a number").because(error))?
    };
    let clock = SystemClock;
    let made = store(config, &clock).make(kind, share, server, minutes, &mut OsRandom)?;
    output::answer(&format!(
        "code\t{}\nexpires_in\t{}\n",
        made.code.expose(),
        made.expires_in
    ))
}

fn cancel(config: &Config) -> Result<()> {
    let clock = SystemClock;
    let count = store(config, &clock).cancel_all()?;
    output::answer(&format!("cancelled\t{count}\n"))
}

/// stdin: one line, the code as typed (maybe with @host); prints the code in groups, then the part after @ (or -).
fn check() -> Result<()> {
    let line = String::from_utf8_lossy(&stdin_bytes()?).trim().to_string();
    let (code, at) = line.split_once('@').unwrap_or((line.as_str(), "-"));
    let norm = pair::normalize(code).ok_or_else(not_a_code)?;
    output::answer(&format!(
        "{}\t{}\n",
        pair::format_code(&norm),
        if at.is_empty() { "-" } else { at }
    ))
}

/// The calling side: the claim request for the typed code.
fn request() -> Result<()> {
    let fields = stdin_fields()?;
    let body = pair::claim_request(
        &norm_from(&fields)?,
        text(&fields, "name"),
        text(&fields, "hostkey"),
    )?;
    output::answer(&format!("{body}\n"))
}

/// The calling side: opens the answer of a claim.
fn open() -> Result<()> {
    let fields = stdin_fields()?;
    let norm = norm_from(&fields)?;
    let answer: Value = serde_json::from_str(text(&fields, "answer")).unwrap_or(Value::Null);
    let inner = pair::open_claim(&norm, text(&fields, "request").as_bytes(), &answer)?.ok_or_else(
        || Error::refused("the answer does not open: wrong code, or not the server that made it"),
    )?;
    output::answer(&opened_lines(&inner))
}

/// The opened answer as `key<TAB>value` lines, with the fingerprint of the host key.
fn opened_lines(inner: &Value) -> String {
    let fingerprint = pair::fingerprint(text(inner, "hostkey")).unwrap_or_else(|| "-".into());
    let fields: Vec<String> = ["server", "host", "share", "login", "domain", "password"]
        .iter()
        .map(|key| format!("{key}\t{}\n", text(inner, key)))
        .collect();
    format!(
        "{}hostkey\t{}\nfingerprint\t{fingerprint}\n",
        fields.concat(),
        text(inner, "hostkey")
    )
}

/// The reverse direction: the push body for a typed receive code.
fn push() -> Result<()> {
    let fields = stdin_fields()?;
    let norm = norm_from(&fields)?;
    let inner = Inner::from_json(&fields)
        .ok_or_else(|| Error::refused("the inner document is not valid"))?;
    let body = pair::push_body(&norm, &inner, &mut OsRandom)?;
    output::answer(&format!("{body}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opened_answer_is_one_line_per_field_in_a_fixed_order() {
        let inner = serde_json::json!({
            "password": "p", "server": "s", "host": "h", "share": "x", "login": "l", "hostkey": "no key"
        });
        assert_eq!(
            opened_lines(&inner),
            "server\ts\nhost\th\nshare\tx\nlogin\tl\ndomain\t\npassword\tp\nhostkey\tno key\nfingerprint\t-\n"
        );
    }
}
