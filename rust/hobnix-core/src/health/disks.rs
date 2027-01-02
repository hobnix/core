//! The checks of the disks (scripts/health-check.sh "Disks"): a SMART verdict that fails, pending sectors, a temperature at the limit, a disk the
//! self-test log rates bad, disks the state database lists as missing or getting worse, the live state of the web interface and the `[[health]]`
//! checks of the packages. Each is read from the script that knows; the rows are `key<TAB>text` as `read -r key text` takes them.

use super::Problem;
use crate::Result;
use crate::ops::notify::tab_fields;
use crate::system::{DiskRead, Host};

#[cfg(test)]
mod tests;

/// At or above this many degrees a disk is reported.
const MAX_TEMPERATURE: f64 = 55.0;

/// The number awk reads at the start of a text (`$9 + 0`): blanks, a sign, digits with a fraction and an exponent; else 0.
fn awk_number(text: &str) -> f64 {
    let text = text.trim_start_matches([' ', '\t']);
    let bytes = text.as_bytes();
    let mut end = 0;
    let digits = |from: usize| {
        bytes.get(from..).map_or(0, |rest| {
            rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
        })
    };
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let whole = digits(end);
    end += whole;
    let mut fraction = 0;
    if bytes.get(end) == Some(&b'.') {
        fraction = digits(end + 1);
        end += 1 + fraction;
    }
    if whole + fraction == 0 {
        return 0.0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    text.get(..end)
        .and_then(|number| number.parse().ok())
        .unwrap_or(0.0)
}

/// The lines `while read -r` takes from a program's output: a last line without a newline is not read.
fn read_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    lines
}

/// The rows `key<TAB>text` of a read, as `IFS=$'\t' read -r key text` takes them.
fn rows(text: &str) -> Vec<Problem> {
    read_lines(text)
        .into_iter()
        .filter_map(|line| {
            let [key, rest] = tab_fields::<2>(line);
            (!key.is_empty()).then(|| Problem::new(key, rest))
        })
        .collect()
}

/// What the `awk` of the script makes of the facts of each disk.
fn from_monitor(text: &str) -> Vec<Problem> {
    let mut found = Vec::new();
    for line in text.split('\n') {
        let columns: Vec<&str> = line.split('\t').collect();
        let column = |number: usize| columns.get(number - 1).copied().unwrap_or_default();
        let (name, model) = (column(1), column(4));
        if column(6) == "FAIL" {
            found.push(Problem::new(
                format!("disk:{name}:smart"),
                format!("disk {name} ({model}) fails its SMART self-assessment"),
            ));
        }
        if column(9) != "-" && awk_number(column(9)) > 0.0 {
            found.push(Problem::new(
                format!("disk:{name}:pending"),
                format!(
                    "disk {name} ({model}) has {} pending sector(s)",
                    awk_number(column(9)).trunc()
                ),
            ));
        }
        if column(5) != "-" && awk_number(column(5)) >= MAX_TEMPERATURE {
            found.push(Problem::new(
                format!("disk:{name}:temp"),
                format!(
                    "disk {name} ({model}) is at {} °C",
                    awk_number(column(5)).trunc()
                ),
            ));
        }
    }
    // the problems go through `read -r key text`: a key that is empty is no problem
    found.retain(|problem| !problem.key.is_empty());
    found
}

/// Disks the self-test log or the SMART values rate BAD (the checks above only see the overall verdict).
fn from_verdicts(text: &str) -> Vec<Problem> {
    read_lines(text)
        .into_iter()
        .filter_map(|line| {
            // `read -r name _ _ model verdict _ why`
            let [name, _, _, model, verdict, _, why] = tab_fields::<7>(line);
            (verdict == "BAD").then(|| {
                Problem::new(
                    format!("disk:{name}:bad"),
                    format!(
                        "disk {name} ({model}) is rated BAD: {why}. Details: hs disk {name} health"
                    ),
                )
            })
        })
        .collect()
}

/// The disks: SMART, pending sectors and temperature, verdicts, the state database, the live state and the packages.
pub(super) fn disks(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    let reads = host.disk_reads();
    // `monitor.sh --disks 2>/dev/null | awk ... || true`
    let mut found = from_monitor(&reads.print(DiskRead::Monitor)?);
    // smartctl reads nothing without root
    if reads.is_root()? {
        found.extend(from_verdicts(&reads.print(DiskRead::Verdicts)?));
    }
    found.extend(rows(&reads.print(DiskRead::StateProblems)?));
    if reads.is_capability_on("live-state")? {
        let live = rows(&reads.print(DiskRead::LiveState)?);
        // `live:slow` is a timing note, no problem (hs doctor shows it)
        found.extend(
            live.into_iter()
                .filter(|problem| problem.key != "live:slow"),
        );
    }
    found.extend(rows(&reads.print(DiskRead::Packages)?));
    Ok(found)
}
