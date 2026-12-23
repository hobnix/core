//! Where an image comes from, as `iso-change.sh` checks it before anything is done: an http(s) URL of a host that is not this server, or the
//! absolute path of a file on this server that is not in the library yet. The refusals, their codes and their words are the script's.

use super::refusal::IsoRefusal;
use crate::Result;
use crate::system::Host;

/// The kind of source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A URL: the plan asks the server for the size.
    Url,
    /// A file on this server.
    Path,
}

/// `[A-Za-z0-9._~-]`: what a host name of the URL is made of.
fn is_host_char(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._~-".contains(letter)
}

/// `[A-Za-z0-9._~%/+=:@,\;\&?-]`: what the path of the URL is made of (bash takes `\;` and `\&` as `;` and `&`; a backslash is not a letter).
fn is_url_path_char(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._~%/+=:@,;&?-".contains(letter)
}

/// `[A-Za-z0-9._/@+\ ~-]`: what the path of a file is made of (bash takes `\ ` as a space; a backslash is not a letter).
fn is_file_path_char(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._/@+ ~-".contains(letter)
}

/// `^https?://[A-Za-z0-9._~-]+(:[0-9]{1,5})?(/[...]*)?$`.
fn is_url_shape(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let after_host = rest.trim_start_matches(is_host_char);
    if after_host.len() == rest.len() {
        return false;
    }
    let after_port = match after_host.strip_prefix(':') {
        Some(with_port) => {
            let digits = with_port.chars().take_while(char::is_ascii_digit).count();
            if !(1..=5).contains(&digits) {
                return false;
            }
            with_port.get(digits..).unwrap_or_default()
        }
        None => after_host,
    };
    match after_port.strip_prefix('/') {
        Some(path) => path.chars().all(is_url_path_char),
        None => after_port.is_empty(),
    }
}

/// `^(0|[1-9][0-9]{0,2})(\.(0|[1-9][0-9]{0,2})){3}$`: an IP address written as four plain numbers.
fn is_plain_address(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            *part == "0"
                || (part.len() <= 3
                    && part.starts_with(|first: char| ('1'..='9').contains(&first))
                    && part.chars().all(|digit| digit.is_ascii_digit()))
        })
}

/// The refusals of a URL, in the order of the script.
fn check_url(url: &str) -> Result<()> {
    if url.chars().count() > 1000 {
        return Err(IsoRefusal::UrlInvalid.refused("the URL is too long"));
    }
    if !is_url_shape(url) {
        return Err(IsoRefusal::UrlInvalid
            .refused("invalid URL (http or https, no user name or password in it)"));
    }
    let after_scheme = url.split_once("://").map_or("", |(_, rest)| rest);
    let host = after_scheme
        .split(['/', ':', '?'])
        .next()
        .unwrap_or_default();
    // curl also reads 2130706433, 0x7f.1 and 0177.0.0.1 as 127.0.0.1
    let digits_and_dots = host
        .chars()
        .all(|letter| letter.is_ascii_digit() || letter == '.');
    let hex_part = host.starts_with("0x")
        || host.starts_with("0X")
        || host.contains(".0x")
        || host.contains(".0X");
    if (digits_and_dots && !is_plain_address(host)) || hex_part {
        return Err(IsoRefusal::UrlInvalid.refused(format!(
            "write an IP address as a.b.c.d (or use a name): {host}"
        )));
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let local = host == "localhost"
        || host.starts_with("127.")
        || host.starts_with("0.")
        || host.starts_with("169.254.")
        || host.ends_with(".localhost");
    if local {
        return Err(IsoRefusal::UrlLocal.refused(format!(
            "this server does not download from itself ({host})"
        )));
    }
    Ok(())
}

/// The refusals of a file path, in the order of the script.
fn check_path(path: &str, host: &Host) -> Result<()> {
    if path.contains("..") {
        return Err(IsoRefusal::PathInvalid.refused("no \"..\" in a path"));
    }
    if !path.chars().all(is_file_path_char) {
        return Err(IsoRefusal::PathInvalid.refused("invalid path"));
    }
    let file = host.iso().source_file(path)?;
    if !file.is_file {
        return Err(IsoRefusal::FileMissing.refused(format!("There is no file '{path}'.")));
    }
    if !file.is_readable {
        return Err(
            IsoRefusal::FileUnreadable.refused(format!("The file '{path}' cannot be read."))
        );
    }
    let dir = host.iso().dir()?;
    if path.starts_with(&format!("{}/", dir.display())) {
        return Err(IsoRefusal::InLibrary.refused("That file is in the library already."));
    }
    Ok(())
}

/// The kind of the source after all its checks held.
pub(super) fn check(source: &str, host: &Host) -> Result<Kind> {
    if source.starts_with("http://") || source.starts_with("https://") {
        check_url(source)?;
        Ok(Kind::Url)
    } else if source.starts_with('/') {
        check_path(source, host)?;
        Ok(Kind::Path)
    } else {
        Err(IsoRefusal::SourceInvalid
            .refused("give an absolute path of a file on this server, or an http(s) URL"))
    }
}

/// `name=${arg%%[?#]*}; name=${name##*/}`: the last part of the source before a query or a fragment.
pub(super) fn derived_name(source: &str) -> &str {
    let before = source.split(['?', '#']).next().unwrap_or_default();
    before.rsplit('/').next().unwrap_or_default()
}

/// `iso_valid_name`: `^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.[iI][sS][oO]$`.
pub(super) fn is_valid_name(name: &str) -> bool {
    let Some(stem) = name
        .len()
        .checked_sub(4)
        .and_then(|cut| name.get(..cut).zip(name.get(cut..)))
        .and_then(|(stem, suffix)| suffix.eq_ignore_ascii_case(".iso").then_some(stem))
    else {
        return false;
    };
    let mut letters = stem.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && stem.chars().count() <= 81
        && letters.all(|letter| letter.is_ascii_alphanumeric() || "._-".contains(letter))
}
