//! The restic snapshots of one volume: which one a restore reads (never a `ct:` snapshot) and the time of a snapshot.

use crate::{Error, Result};
use serde_json::Value;

/// One restic snapshot of a volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    /// The full snapshot id.
    pub id: String,
    /// Seconds since 1970 of the snapshot.
    pub time: i64,
    /// The folder the snapshot was made of (the mount folder of the backup).
    pub folder: String,
}

/// The tag every snapshot of a volume has.
pub(super) fn volume_tag(pool: &str, volume: &str) -> String {
    format!("volume:{pool}:{volume}")
}

fn parse_number(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date `(year, month, day)` of a number of days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `YYYYMMDD` (UTC) of an epoch second, for the name of a restored volume.
pub(super) fn date_stamp(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    format!("{year:04}{month:02}{day:02}")
}

/// Epoch seconds of an RFC 3339 time as restic writes it (`2026-12-13T04:00:12.5+01:00`); None when it does not read so.
pub(super) fn parse_time(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once('T')?;
    let mut date_parts = date.split('-');
    let year = parse_number(date_parts.next()?)?;
    let month = parse_number(date_parts.next()?)?;
    let day = parse_number(date_parts.next()?)?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let split_at = rest.find(['Z', '+', '-'])?;
    let (clock, zone) = rest.split_at(split_at);
    let clock = clock.split('.').next()?;
    let mut clock_parts = clock.split(':');
    let hour = parse_number(clock_parts.next()?)?;
    let minute = parse_number(clock_parts.next()?)?;
    let second = parse_number(clock_parts.next()?)?;
    if clock_parts.next().is_some() {
        return None;
    }
    let offset = match zone.split_at_checked(1)? {
        ("Z", "") => 0,
        (sign @ ("+" | "-"), digits) => {
            let (zone_hour, zone_minute) = digits.split_once(':')?;
            let seconds = parse_number(zone_hour)? * 3600 + parse_number(zone_minute)? * 60;
            if sign == "+" { seconds } else { -seconds }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// The snapshots in restic's `snapshots --json` answer that carry `tag`; one that does not read right is skipped.
///
/// # Errors
/// `Failed` when the answer is not a JSON list.
pub(super) fn parse(answer: &str, tag: &str) -> Result<Vec<SnapshotInfo>> {
    let list: Value = serde_json::from_str(answer).map_err(|error| {
        Error::failed("restic snapshots: the answer is not JSON").because(error)
    })?;
    let items = list
        .as_array()
        .ok_or_else(|| Error::failed("restic snapshots: the answer is not a list"))?;
    let mut found = Vec::new();
    for item in items {
        let tagged = item
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|candidate| candidate.as_str() == Some(tag)));
        let id = item.get("id").and_then(Value::as_str);
        let time = item
            .get("time")
            .and_then(Value::as_str)
            .and_then(parse_time);
        let folder = item
            .get("paths")
            .and_then(Value::as_array)
            .and_then(|paths| paths.first())
            .and_then(Value::as_str);
        if let (true, Some(id), Some(time), Some(folder)) = (tagged, id, time, folder) {
            found.push(SnapshotInfo {
                id: id.to_string(),
                time,
                folder: folder.to_string(),
            });
        }
    }
    Ok(found)
}

/// The snapshot to restore: the newest, or the one whose id starts with `wanted`.
pub(super) fn pick(snapshots: Vec<SnapshotInfo>, wanted: Option<&str>) -> Option<SnapshotInfo> {
    match wanted {
        None => snapshots.into_iter().max_by_key(|snapshot| snapshot.time),
        Some(prefix) => snapshots
            .into_iter()
            .find(|snapshot| snapshot.id.starts_with(prefix)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_with_their_zone() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        let midnight = days_from_civil(2026, 12, 13) * 86_400;
        assert_eq!(
            parse_time("2026-12-13T04:00:12.123456789+01:00"),
            Some(midnight + 3 * 3600 + 12)
        );
        assert_eq!(
            parse_time("2026-12-13T04:00:12-02:30"),
            Some(midnight + 4 * 3600 + 12 + 9000)
        );
        assert_eq!(parse_time("yesterday"), None);
        assert_eq!(parse_time("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn a_date_stamp_is_the_utc_day() {
        assert_eq!(date_stamp(0), "19700101");
        assert_eq!(
            date_stamp(days_from_civil(2026, 12, 14) * 86_400 + 86_399),
            "20261214"
        );
        assert_eq!(
            date_stamp(days_from_civil(2024, 2, 29) * 86_400),
            "20240229"
        );
    }

    #[test]
    fn only_snapshots_with_the_tag_count_and_the_newest_wins() {
        let answer = r#"[
            {"id":"aaaa1111","time":"2026-12-10T04:00:00Z","paths":["/m/p/v"],"tags":["volume","volume:p:v"]},
            {"id":"bbbb2222","time":"2026-12-12T04:00:00Z","paths":["/m/p/v"],"tags":["volume","volume:p:v"]},
            {"id":"cccc3333","time":"2026-12-13T04:00:00Z","paths":["/x"],"tags":["ct:v"]},
            {"id":"dddd4444","time":"broken","paths":["/m/p/v"],"tags":["volume:p:v"]}
        ]"#;
        let found = parse(answer, "volume:p:v").unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(pick(found.clone(), None).unwrap().id, "bbbb2222");
        assert_eq!(pick(found.clone(), Some("aaaa")).unwrap().id, "aaaa1111");
        assert!(pick(found, Some("cccc")).is_none());
        assert!(parse("{}", "t").is_err());
        assert!(parse("nope", "t").is_err());
    }
}
