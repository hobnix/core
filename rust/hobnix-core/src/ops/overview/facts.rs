//! The facts of the Overview, each made from the text a source printed, as the `awk` and `sed` of scripts/overview-status.sh make them.

/// `awk -F= -v k=<key> '$1 == k { print $2; exit }'`: the second `=` field of the first line whose first field is the key.
fn field_of<'a>(text: &'a str, key: &str) -> &'a str {
    text.split('\n')
        .find_map(|line| {
            let mut parts = line.split('=');
            (parts.next() == Some(key)).then(|| parts.next().unwrap_or_default())
        })
        .unwrap_or_default()
}

/// `backup <status> <age>`: the state of the last backup and the seconds since the last good one (`-` when there is none).
pub(super) fn backup(text: &str, now: i64) -> String {
    let status = field_of(text, "status");
    let status = if status.is_empty() { "new" } else { status };
    let last_ok = field_of(text, "last_ok");
    // bash does the sum: a time that is not a plain number is no age
    let age = last_ok
        .parse::<i64>()
        .ok()
        .filter(|_| last_ok.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or_else(|| "-".to_string(), |time| (now - time).to_string());
    format!("backup\t{status}\t{age}\n")
}

/// `encryption <locked|open|none>`: the marker of a locked boot, else what `unlock --status` says; None when it says nothing known.
pub(super) fn encryption(status: &str, marker: bool) -> Option<&'static str> {
    let lines: Vec<&str> = status.split('\n').collect();
    let locked = lines
        .iter()
        .any(|line| line.contains("LOCKED") && !line.contains("not yet of this server"));
    if marker || locked {
        Some("locked")
    } else if lines.iter().any(|line| line.contains("Nothing encrypted")) {
        Some("none")
    } else if lines.iter().any(|line| line.contains(" open")) {
        Some("open")
    } else {
        None
    }
}

/// `job <unit> <result> <last run> <next run>` for the two timers of the bulk pool; `noparity` stands for the result of both when the pool has
/// no parity disk (the units skip their run then).
pub(super) fn jobs(rows: &str, no_parity: bool) -> String {
    let mut lines = String::new();
    for unit in ["hs-bulk-sync.service", "hs-bulk-scrub.service"] {
        for row in rows.split('\n') {
            let columns: Vec<&str> = row.split('\t').collect();
            let column = |number: usize| columns.get(number - 1).copied().unwrap_or_default();
            if column(1) == unit {
                let result = if no_parity { "noparity" } else { column(5) };
                lines.push_str(&["job", column(1), result, column(4), column(3)].join("\t"));
                lines.push('\n');
            }
        }
    }
    lines
}

/// The text after the last `needle` of a line, without the blanks that follow it: `sed 's/^.*<needle> *//'`.
fn after_last<'a>(line: &'a str, needle: &str) -> Option<&'a str> {
    line.rfind(needle)
        .and_then(|at| line.get(at + needle.len()..))
        .map(|rest| rest.trim_start_matches(' '))
}

/// `sed -n 's/.*(\([0-9.]*\)%).*/\1/p'`: the digits and dots of the last `(<digits>%)` in the text; empty when there is none.
fn percent_of(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for close in (0..bytes.len()).rev() {
        if bytes.get(close) == Some(&b'%') && bytes.get(close + 1) == Some(&b')') {
            let mut start = close;
            while start > 0
                && bytes
                    .get(start - 1)
                    .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
            {
                start -= 1;
            }
            if start > 0 && bytes.get(start - 1) == Some(&b'(') {
                return text.get(start..close).map(str::to_string);
            }
        }
    }
    None
}

/// `cache <used of text> <percent>`: the line of the SSD pool of `share-cache status`.
pub(super) fn cache(text: &str) -> Option<String> {
    let used = text
        .split('\n')
        .find_map(|line| after_last(line, "On the SSD pool:"))?;
    if used.is_empty() {
        return None;
    }
    let percent = percent_of(used).filter(|digits| !digits.is_empty());
    Some(format!(
        "cache\t{used}\t{}\n",
        percent.as_deref().unwrap_or("0")
    ))
}

/// `smart <number of disks> <WATCH and BAD disks>`.
pub(super) fn smart(text: &str) -> Option<String> {
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        return None;
    }
    let (mut count, mut flagged) = (0_usize, Vec::new());
    for line in text.split('\n') {
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() >= 5 {
            count += 1;
            let verdict = columns.get(4).copied().unwrap_or_default();
            if verdict == "WATCH" || verdict == "BAD" {
                flagged.push(format!(
                    "{} {verdict}",
                    columns.first().copied().unwrap_or_default()
                ));
            }
        }
    }
    Some(format!("smart\t{count}\t{}\n", flagged.join(",")))
}

/// `hottest <disk> <degrees>`: the first disk with the highest temperature that is a whole number above zero.
pub(super) fn hottest(text: &str) -> Option<String> {
    let (mut best, mut name) = (0_u64, "");
    for line in text.split('\n') {
        let columns: Vec<&str> = line.split('\t').collect();
        let temperature = columns.get(4).copied().unwrap_or_default();
        let degrees = temperature
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| temperature.parse::<u64>().ok())
            .flatten();
        if let Some(degrees) = degrees.filter(|degrees| *degrees > best) {
            best = degrees;
            name = columns.first().copied().unwrap_or_default();
        }
    }
    (!name.is_empty()).then(|| format!("hottest\t{name}\t{best}\n"))
}

/// `event <when> <what>`: the last line of the disk event log.
pub(super) fn event(text: &str) -> String {
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        return String::new();
    }
    text.split('\n')
        .map(|line| {
            let columns: Vec<&str> = line.split('\t').collect();
            let mut row = format!(
                "event\t{}\t{}",
                columns.first().copied().unwrap_or_default(),
                columns.get(1).copied().unwrap_or_default()
            );
            for extra in columns.iter().skip(2) {
                row.push(' ');
                row.push_str(extra);
            }
            row.push('\n');
            row
        })
        .collect::<Vec<_>>()
        .concat()
}

/// `hobnix_version`: the version words only, else `-`.
pub(super) fn version(text: &str) -> String {
    let valid = !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._+-".contains(character));
    format!("version\t{}\n", if valid { text } else { "-" })
}
