//! `hobnix health report --acked <n> [--no-heartbeat]`: the end of a real run of `scripts/health-check.sh`. The open problems come on the input
//! as `key NUL text NUL` for each, never as arguments. Any exit but 0 says: the script does this part itself.

use crate::output;
use hobnix_core::health::{Problem, ReportRun, report};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::io::Read as _;

const USAGE: &str = "usage: hobnix health report --acked <n> [--no-heartbeat]";
/// The problems of a server are a few kilobytes; more than this is not read.
const INPUT_LIMIT: u64 = 1 << 20;
/// The time limit of the heartbeat in seconds (`NTFY_TIMEOUT=15` of the script).
const HEARTBEAT_TIMEOUT: &str = "15";

/// The problems of `key NUL text NUL ...`; None when the last record is not whole.
fn parse_problems(input: &str) -> Option<Vec<Problem>> {
    if input.is_empty() {
        return Some(Vec::new());
    }
    let mut fields = input.strip_suffix('\0')?.split('\0');
    let mut problems = Vec::new();
    while let Some(key) = fields.next() {
        problems.push(Problem {
            key: key.to_string(),
            text: fields.next()?.to_string(),
        });
    }
    Some(problems)
}

fn parse_words(args: &[String]) -> Option<(usize, bool)> {
    match args {
        [flag, count] if flag == "--acked" => Some((count.parse().ok()?, true)),
        [flag, count, last] if flag == "--acked" && last == "--no-heartbeat" => {
            Some((count.parse().ok()?, false))
        }
        _ => None,
    }
}

fn read_input() -> Result<String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(INPUT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|cause| Error::failed(format!("the problems cannot be read: {cause}")))?;
    if u64::try_from(bytes.len()).is_ok_and(|length| length > INPUT_LIMIT) {
        return Err(Error::refused("too many problems to read"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (acked, with_heartbeat) = parse_words(args).ok_or_else(|| Error::refused(USAGE))?;
    let open = parse_problems(&read_input()?).ok_or_else(|| Error::refused(USAGE))?;
    let request = ReportRun {
        open,
        acked,
        with_heartbeat,
    };
    let heartbeat_config = Config::from_variables(
        std::env::vars_os().chain([("NTFY_TIMEOUT".into(), HEARTBEAT_TIMEOUT.into())]),
    );
    let is_strict = std::env::var("HS_NOTIFY_STRICT").is_ok_and(|value| !value.is_empty());
    let lines = report(
        &Host::from_config(config),
        &Host::from_config(&heartbeat_config),
        &request,
        is_strict,
    )?;
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_records_are_read_and_a_cut_one_is_refused() {
        let problems = parse_problems("a\0first\nline\0b\0\0").expect("two");
        assert_eq!(problems.len(), 2);
        assert_eq!(
            problems.first().map(|problem| problem.text.as_str()),
            Some("first\nline")
        );
        assert_eq!(parse_problems(""), Some(Vec::new()));
        assert_eq!(parse_problems("a\0text"), None);
        assert_eq!(parse_problems("a\0text\0b\0"), None);
    }
}
