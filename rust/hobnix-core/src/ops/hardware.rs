//! `hardware`: the processor and the sensors of the board as key lines. The lines are those of scripts/hardware.sh (`hs sys hardware`),
//! byte for byte (tests/hardware-rust.sh compares them). Read only; what is missing is left out and the answer is always good.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Chip, Host, Reading, ReadingKind};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// The operation `hardware`.
pub(crate) struct HardwareShow;

/// The lines, each ended by a newline.
pub(crate) struct HardwareRows(String);

impl SysLines for HardwareRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The chips that belong to the disks, the graphics card or the radio: they have their own reads.
const SKIPPED_CHIPS: [&str; 5] = ["nvme", "drivetemp", "nvidia", "amdgpu", ""];
/// A temperature outside this range is a broken sensor.
const DEGREES: std::ops::RangeInclusive<i64> = 1..=149;

impl Read for HardwareShow {
    type Input = NoInput;
    type Output = HardwareRows;

    const DECLARATION: Declaration = Declaration {
        name: "hardware",
        summary: "The processor and the sensors of the board",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<HardwareRows> {
        let sensors = host.sensors();
        let mut lines = String::new();
        if let Some(text) = sensors.cpu_info()? {
            cpu_lines(&text, &mut lines);
        }
        for chip in sensors.chips()? {
            chip_lines(&chip, &mut lines);
        }
        Ok(HardwareRows(lines))
    }
}

/// `clean` of the script: no tab, carriage return or newline, no space at either end, runs of spaces made one.
fn clean(text: &str) -> String {
    let without: String = text
        .chars()
        .filter(|character| !matches!(character, '\t' | '\r' | '\n'))
        .collect();
    let mut cleaned = String::with_capacity(without.len());
    for character in without.trim_matches(' ').chars() {
        if character == ' ' && cleaned.ends_with(' ') {
            continue;
        }
        cleaned.push(character);
    }
    cleaned
}

/// The value of the first line `<key>[[:space:]]*:[[:space:]]*<value>`, as the `sed` of the script finds it.
fn first_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix(key)?;
        let after_colon = rest.trim_start_matches(is_space).strip_prefix(':')?;
        Some(after_colon.trim_start_matches(is_space))
    })
}

/// `[[:space:]]` of the C locale.
fn is_space(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')
}

fn cpu_lines(text: &str, lines: &mut String) {
    let model = clean(first_value(text, "model name").unwrap_or_default());
    if !model.is_empty() {
        push_row(lines, &["cpu-model", &model]);
    }
    let threads = text
        .lines()
        .filter(|line| first_value(line, "processor").is_some())
        .count();
    let cores = core_count(text, threads);
    if cores.parse::<i64>().is_ok_and(|number| number > 0) {
        push_row(lines, &["cpu-cores", &cores]);
    }
    if threads > 0 {
        push_row(lines, &["cpu-threads", &threads.to_string()]);
    }
}

/// The distinct (physical id, core id) pairs; else the line `cpu cores`; else the number of processors. Text, as the script prints it.
fn core_count(text: &str, threads: usize) -> String {
    let mut seen = BTreeSet::new();
    let mut physical = 0;
    for line in text.lines() {
        if line.starts_with("physical id") {
            physical = awk_number(field_after_colon(line));
        } else if line.starts_with("core id") {
            seen.insert((physical, awk_number(field_after_colon(line))));
        }
    }
    if !seen.is_empty() {
        return seen.len().to_string();
    }
    let from_line = clean(first_value(text, "cpu cores").unwrap_or_default());
    // `[ -n x ] && [ x -gt 0 ] 2>/dev/null || cores=$threads`: a text that is no positive whole number gives the processors
    if from_line.parse::<i64>().is_ok_and(|number| number > 0) {
        from_line
    } else {
        threads.to_string()
    }
}

/// `$2` of `awk -F:`: what stands between the first and the second colon.
fn field_after_colon(line: &str) -> &str {
    line.split(':').nth(1).unwrap_or_default()
}

/// `$2 + 0` of awk: the whole number the text starts with (blanks, a sign and digits), else 0.
fn awk_number(text: &str) -> i64 {
    let trimmed = text.trim_start_matches([' ', '\t']);
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let end = digits
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(digits.len());
    let number = digits
        .get(..end)
        .and_then(|run| run.parse::<i64>().ok())
        .unwrap_or(0);
    if negative { -number } else { number }
}

fn chip_lines(chip: &Chip, lines: &mut String) {
    let name = clean(&chip.name);
    if SKIPPED_CHIPS.contains(&name.as_str()) || name.starts_with("iwlwifi") {
        return;
    }
    for reading in &chip.readings {
        match reading.kind {
            ReadingKind::Temperature => temperature_line(&name, reading, lines),
            ReadingKind::Fan => fan_line(&name, reading, lines),
        }
    }
}

fn temperature_line(chip: &str, reading: &Reading, lines: &mut String) {
    let value = reading.value.as_str();
    if value.is_empty()
        || value
            .chars()
            .any(|character| !character.is_ascii_digit() && character != '-')
    {
        return;
    }
    // bash divides as a whole number towards zero
    let Some(degrees) = value
        .parse::<i64>()
        .ok()
        .map(|thousandths| thousandths / 1000)
    else {
        return;
    };
    if !DEGREES.contains(&degrees) {
        return;
    }
    let name = nice_name(chip, &clean(&reading.label), &reading.id);
    push_row(lines, &["temp", &name, &degrees.to_string()]);
}

fn fan_line(chip: &str, reading: &Reading, lines: &mut String) {
    let value = reading.value.as_str();
    if value.is_empty() || !value.chars().all(|character| character.is_ascii_digit()) {
        return;
    }
    let label = clean(&reading.label);
    let name = if label.is_empty() {
        format!("{chip} {}", reading.id)
    } else {
        label
    };
    push_row(lines, &["fan", &name, value]);
}

/// `nice_name` of the script, a `case` over `chip:label`.
fn nice_name(chip: &str, label: &str, fallback: &str) -> String {
    let key = format!("{chip}:{label}");
    if key.starts_with("coretemp:Package") {
        "CPU package".to_string()
    } else if key.starts_with("coretemp:Core") {
        format!("CPU {}", lower_first(label))
    } else if key == "k10temp:Tctl" || key == "k10temp:Tdie" {
        "CPU".to_string()
    } else if key.ends_with(':') {
        format!("{chip} {fallback}")
    } else {
        label.to_string()
    }
}

/// `${label,}`: the first letter in lower case.
fn lower_first(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(characters).collect()
    })
}

fn push_row(lines: &mut String, fields: &[&str]) {
    lines.push_str(&fields.join("\t"));
    lines.push('\n');
}
