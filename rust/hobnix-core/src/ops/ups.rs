//! `ups status`: the UPS as key and value lines, as `hs sys ups status` prints them (`status` of scripts/ups.sh). The lines are those of the
//! script, byte for byte (tests/ups-rust.sh compares them). Read only; a UPS that cannot be read is `reachable no`, never a failure.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The operation `ups status`.
pub(crate) struct UpsStatus;

/// The lines, each ended by a newline.
pub(crate) struct UpsRows(String);

impl SysLines for UpsRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The name of the UPS when the file does not give one.
const DEFAULT_NAME: &str = "ups";

impl Read for UpsStatus {
    type Input = NoInput;
    type Output = UpsRows;

    const DECLARATION: Declaration = Declaration {
        name: "ups status",
        summary: "The UPS: state, charge, runtime and load",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<UpsRows> {
        status_lines(host).map(UpsRows)
    }
}

/// The lines of `hs sys ups status`, each ended by a newline (what `status` of the script prints); the health check reads them too.
pub(crate) fn status_lines(host: &Host) -> Result<String> {
    let ups = host.ups();
    let Some(settings) = ups.settings_text()? else {
        return Ok("configured\tno\n".to_string());
    };
    let name = value_of(&settings, "name")
        .filter(|name| !name.is_empty())
        .unwrap_or(DEFAULT_NAME);
    let reading = ups
        .variables(name)?
        .filter(|text| !text.trim_end_matches('\n').is_empty())
        .map(|text| Reading::of(&text));
    let reachable = if reading.is_some() { "yes" } else { "no" };
    let reading = reading.unwrap_or_default();
    let fields = [
        ("configured", "yes"),
        ("name", name),
        ("reachable", reachable),
        ("status", &reading.status),
        ("state", state_of(&reading.status)),
        ("charge", &reading.charge),
        ("runtime", &reading.runtime),
        ("load", &reading.load),
        ("input_voltage", &reading.input_voltage),
        ("model", &reading.model),
        ("replace", replace_of(&reading.status)),
    ];
    let mut lines = String::new();
    for (key, value) in fields {
        for word in [key, "\t", value, "\n"] {
            lines.push_str(word);
        }
    }
    Ok(lines)
}

/// `sed -n "s/^<key>=//p" file | head -n1`: the rest of the first line that starts with `<key>=`.
fn value_of<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    // the lines end at a newline only: a carriage return is part of the value
    text.split('\n').find_map(|line| {
        line.strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
    })
}

/// What `upsc` told, as the variables of `read_ups`.
#[derive(Default)]
struct Reading {
    status: String,
    charge: String,
    runtime: String,
    load: String,
    input_voltage: String,
    model: String,
}

impl Reading {
    fn of(text: &str) -> Reading {
        let mut reading = Reading::default();
        for line in text.split('\n') {
            let (key, value) = split_line(line);
            match key {
                "ups.status" => reading.status = value.to_string(),
                "battery.charge" => reading.charge = value.to_string(),
                "battery.runtime" => reading.runtime = value.to_string(),
                "ups.load" => reading.load = value.to_string(),
                "input.voltage" => reading.input_voltage = value.to_string(),
                "ups.model" | "device.model" if reading.model.is_empty() => {
                    reading.model = value.to_string();
                }
                _ => {}
            }
        }
        reading
    }
}

/// `IFS=': ' read -r key value`: blanks in front are dropped, the key ends at a blank or a colon, one colon with the blanks around it
/// separates, the rest is the value without the blanks at its end; a value that is one word and a colon loses the colon.
fn split_line(line: &str) -> (&str, &str) {
    let line = line.trim_start_matches(' ');
    let end = line.find([' ', ':']).unwrap_or(line.len());
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start_matches(' ');
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let value = rest.trim_matches(' ');
    let value = value.trim_end_matches(' ');
    if let Some(word) = value.strip_suffix(':') {
        let word = word.trim_end_matches(' ');
        if !word.contains([' ', ':']) {
            return (key, word);
        }
    }
    (key, value)
}

/// The flags of `ups.status` as the script judges them: low battery first, then on battery, then online.
fn state_of(status: &str) -> &'static str {
    let flags = format!(" {status} ");
    if flags.contains(" LB ") {
        "low"
    } else if flags.contains(" OB ") || flags.contains(" DISCHRG ") {
        "battery"
    } else if flags.contains(" OL ") {
        "online"
    } else {
        "unknown"
    }
}

fn replace_of(status: &str) -> &'static str {
    if format!(" {status} ").contains(" RB ") {
        "yes"
    } else {
        "no"
    }
}
