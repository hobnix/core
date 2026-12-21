//! The end date of a certificate as `openssl` writes it (`Dec 20 12:00:00 2036 GMT`, the day padded with a space below 10) in seconds
//! since 1970, as `date -d` reads it.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days from 1970-01-01 to the given day of the proleptic Gregorian calendar.
fn days_since_epoch(year: i64, month: i64, day: i64) -> i64 {
    let shifted_year = if month <= 2 { year - 1 } else { year };
    let era = shifted_year.div_euclid(400);
    let year_of_era = shifted_year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The seconds since 1970 of `text`; None when it is not that form or names no real time.
pub(super) fn seconds_of(text: &str) -> Option<i64> {
    let mut words = text.split_whitespace();
    let month_word = words.next()?;
    let month = i64::try_from(MONTHS.iter().position(|name| *name == month_word)?).ok()? + 1;
    let day: i64 = words.next()?.parse().ok()?;
    let mut clock = words.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    let year: i64 = words.next()?.parse().ok()?;
    if words.next() != Some("GMT") || words.next().is_some() {
        return None;
    }
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(days_since_epoch(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::seconds_of;

    #[test]
    fn a_date_of_openssl_is_read_as_utc() {
        assert_eq!(seconds_of("Jan  1 00:00:00 1970 GMT"), Some(0));
        assert_eq!(seconds_of("Dec 20 12:00:00 2026 GMT"), Some(1_797_768_000));
        assert_eq!(seconds_of("Feb 29 23:59:59 2028 GMT"), Some(1_835_481_599));
    }

    #[test]
    fn what_is_no_date_is_none() {
        for text in [
            "",
            "soon",
            "Dec 20 12:00:00 2026",
            "Dec 40 12:00:00 2026 GMT",
            "Foo 20 12:00:00 2026 GMT",
        ] {
            assert_eq!(seconds_of(text), None, "{text}");
        }
    }
}
