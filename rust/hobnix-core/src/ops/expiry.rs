//! `expiry list`: the things that run out on a date, as `hs sys expiry list` prints them (`--list` of scripts/expiry.sh): name, date, days
//! left, state (`ok|soon|due|expired|invalid`) and how to renew, tab separated. The lines are those of the script, byte for byte
//! (tests/expiry-rust.sh compares them). Read only.

use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};

mod change;
#[cfg(test)]
mod tests;

pub(crate) use change::{ExpiryAdd, ExpiryRemove};
pub use change::{ExpiryRefusal, check_date, check_name, check_renew};

/// The operation `expiry list`.
pub(crate) struct ExpiryList;

/// The lines, each ended by a newline.
pub(crate) struct ExpiryRows(String);

impl SysLines for ExpiryRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// An entry is reported "soon" this many days before its date, "due" this many days before.
const SOON_DAYS: i64 = 30;
const DUE_DAYS: i64 = 7;

impl Read for ExpiryList {
    type Input = NoInput;
    type Output = ExpiryRows;

    const DECLARATION: Declaration = Declaration {
        name: "expiry list",
        summary: "The things that run out on a date, with the days left",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ExpiryRows> {
        list_lines(host).map(ExpiryRows)
    }
}

/// The lines of `hs sys expiry list`, each ended by a newline (what `--list` of the script prints); the health check reads them too.
pub(crate) fn list_lines(host: &Host) -> Result<String> {
    let expiry = host.expiry();
    let Some(text) = expiry.list_text()? else {
        return Ok(String::new());
    };
    // the script cannot count without today; it ends with an arithmetic error
    let today = expiry
        .today()?
        .as_deref()
        .and_then(day_number)
        .ok_or_else(|| Error::failed("today's date cannot be told"))?;
    let mut lines = String::new();
    for entry in entries(&text) {
        let (days, state) = match day_number(entry.date) {
            Some(day) => {
                let left = day - today;
                (left.to_string(), state_of(left))
            }
            None => ("-".to_string(), "invalid"),
        };
        for word in [
            entry.name, "\t", entry.date, "\t", &days, "\t", state, "\t", entry.how, "\n",
        ] {
            lines.push_str(word);
        }
    }
    Ok(lines)
}

fn state_of(days_left: i64) -> &'static str {
    if days_left < 0 {
        "expired"
    } else if days_left <= DUE_DAYS {
        "due"
    } else if days_left <= SOON_DAYS {
        "soon"
    } else {
        "ok"
    }
}

/// One line of the list file.
struct Entry<'a> {
    name: &'a str,
    date: &'a str,
    how: &'a str,
}

/// The entries as `while IFS=$'\t' read -r name date how` gets them: a line without its newline at the end of the file is not read, a tab
/// is a blank of `IFS` (leading ones are dropped, a run of tabs is one separator, trailing ones are dropped from the rest), an empty
/// name or one that starts with `#` is skipped.
fn entries(text: &str) -> impl Iterator<Item = Entry<'_>> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    lines.into_iter().filter_map(|line| {
        let (name, rest) = split_field(line);
        let (date, rest) = split_field(rest);
        let how = rest.trim_matches('\t');
        (!name.is_empty() && !name.starts_with('#')).then_some(Entry { name, date, how })
    })
}

/// The first field of `text` and what follows its separator.
fn split_field(text: &str) -> (&str, &str) {
    let text = text.trim_start_matches('\t');
    text.split_once('\t').unwrap_or((text, ""))
}

/// Days since 1970-01-01 of `YYYY-MM-DD` when it is a date of the calendar (`day_no` of the script); None otherwise.
fn day_number(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
    if !shape {
        return None;
    }
    let year: i64 = text.get(..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..)?.parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The proleptic Gregorian calendar, as `date -d` counts it.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
