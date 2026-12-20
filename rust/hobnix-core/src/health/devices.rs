//! The checks of what is plugged in or entered by hand: a temporary disk left mounted, the UPS, and the things that run out on a date
//! (scripts/health-check.sh). The UPS and the expiry list are read through the same code as `hs sys ups status` and `hs sys expiry list`.

use super::Problem;
use crate::Result;
use crate::ops::notify::tab_fields;
use crate::ops::{expiry, ups};
use crate::system::Host;

const DAY: i64 = 86_400;

/// The scheduled jobs and what the shares depend on: a service that has failed.
pub(super) fn services(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    Ok(host
        .health_state()
        .failed_services()?
        .into_iter()
        .map(|unit| {
            Problem::new(
                format!("unit:{unit}"),
                format!("{unit} failed. Details: journalctl -u {unit}"),
            )
        })
        .collect())
}

/// A disk mounted with `hs disk temp` and forgotten: two days or more.
pub(super) fn temp_disks(host: &Host, now: i64) -> Result<Vec<Problem>> {
    Ok(host
        .health_state()
        .temp_disks()?
        .iter()
        .filter_map(|disk| {
            // a disk mounted by hand has no `.since` file: not one of ours
            let since: i64 = disk
                .text
                .chars()
                .all(|character| character.is_ascii_digit())
                .then(|| disk.text.parse().ok())
                .flatten()?;
            let days = (now - since) / DAY;
            (days >= 2).then(|| {
                Problem::new(
                    format!("temp:{}", disk.name),
                    format!(
                        "temp disk {name} has been mounted for {days} days (and is shared as temp-{name}). Done with it? hs disk temp eject {name}",
                        name = disk.name
                    ),
                )
            })
        })
        .collect())
}

/// `ups_get`: the value of the first line `<key><TAB><value>`.
fn ups_value<'a>(lines: &'a str, key: &str) -> &'a str {
    lines
        .split('\n')
        .find_map(|line| {
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('\t'))
        })
        .unwrap_or_default()
}

/// The UPS (only when `/etc/hs/ups` exists): not reachable, on battery, low, or its battery to be replaced.
pub(super) fn ups(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    if host.ups().settings_text()?.is_none() {
        return Ok(Vec::new());
    }
    // `ups.sh status ... || true`: a UPS that cannot be asked gives no lines, which reads as not reachable
    let lines = ups::status_lines(host).unwrap_or_default();
    let mut found = Vec::new();
    if ups_value(&lines, "reachable") != "yes" {
        found.push(Problem::new(
            "ups:unreachable",
            "the UPS cannot be read. Look: hs ups",
        ));
        return Ok(found);
    }
    match ups_value(&lines, "state") {
        "battery" => found.push(Problem::new(
            "ups:onbattery",
            format!(
                "the power is out, the server runs on the UPS battery (charge {}%). Look: hs ups",
                ups_value(&lines, "charge")
            ),
        )),
        "low" => found.push(Problem::new(
            "ups:lowbattery",
            "the power is out and the UPS battery is low. Look: hs ups",
        )),
        _ => {}
    }
    if ups_value(&lines, "replace") == "yes" {
        found.push(Problem::new(
            "ups:replace",
            "the UPS says its battery should be replaced. Look: hs ups",
        ));
    }
    Ok(found)
}

/// Things that run out on a date, 30 days before ("soon"), 7 days before ("due") and after the date ("expired"); the key changes with the
/// stage, so each stage is sent.
pub(super) fn expiry(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    if host.expiry().list_text()?.is_none() {
        return Ok(Vec::new());
    }
    let lines = expiry::list_lines(host).unwrap_or_default();
    let mut found = Vec::new();
    for line in lines.split('\n') {
        // the line is read again as `read` splits it: a missing date shifts the other columns
        let [name, date, days, state, how] = tab_fields::<5>(line);
        if name.is_empty() {
            continue;
        }
        let fix = if how.is_empty() {
            String::new()
        } else {
            format!(" Renew: {how}")
        };
        let problem = match state {
            "soon" => Some((
                "soon",
                format!("{name} runs out on {date} (in {days} days).{fix}"),
            )),
            "due" => Some((
                "due",
                format!("{name} runs out on {date} (in {days} day(s)): renew it now.{fix}"),
            )),
            "expired" => days.parse::<i64>().ok().map(|left| {
                (
                    "expired",
                    format!("{name} ran out on {date} ({} day(s) ago).{fix}", -left),
                )
            }),
            "invalid" => Some((
                "invalid",
                format!(
                    "the date of the entry {name} ('{date}') is not YYYY-MM-DD. Fix: hs expiry add {name} <YYYY-MM-DD>"
                ),
            )),
            _ => None,
        };
        if let Some((stage, text)) = problem {
            found.push(Problem::new(format!("expiry:{name}:{stage}"), text));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
