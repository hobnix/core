//! A least-squares line through the readings of a volume. The order of the float operations is that of scripts/forecast.py, the sums
//! included (Python's `sum` of floats carries what each addition loses), so both say the same at the edge of a day.

use std::time::Duration;

use super::{as_float, whole_number};

const DAY_SECONDS: i64 = 86_400;

/// One reading: when, the bytes used and the size.
type Reading = (i64, i64, i64);

/// Which readings count and how many are needed.
#[derive(Debug)]
pub(super) struct Window {
    min_days: i64,
    min_samples: i64,
    days: i64,
}

impl Window {
    /// `--min-days`, `--min-samples` and `--window` with the standards 3, 6 and 30; a value that is no number gives the standard.
    pub(super) fn from_options(options: &[&str]) -> Window {
        let option = |name: &str, standard: i64| {
            let mut words = options.iter().skip_while(|word| **word != name).skip(1);
            words
                .next()
                .and_then(|word| whole_number(word))
                .unwrap_or(standard)
        };
        Window {
            min_days: option("--min-days", 3),
            min_samples: option("--min-samples", 6),
            days: option("--window", 30),
        }
    }
}

/// The line through the readings of the window: its slope in bytes per second and the newest reading.
struct Fit {
    slope: f64,
    used: i64,
    size: i64,
}

fn readings(input: &str) -> Vec<Reading> {
    input
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((
                whole_number(words.next()?)?,
                whole_number(words.next()?)?,
                whole_number(words.next()?)?,
            ))
        })
        .collect()
}

/// `sum()` of floats in `CPython` 3.12 and later (Neumaier).
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0_f64, 0.0_f64);
    for value in values {
        let next = total + value;
        lost += if total.abs() >= value.abs() {
            (total - next) + value
        } else {
            (value - next) + total
        };
        total = next;
    }
    if lost.is_finite() {
        total + lost
    } else {
        total
    }
}

/// The mean of whole numbers, summed exactly; None without numbers or when the sum does not fit.
fn mean(numbers: &[i64]) -> Option<f64> {
    let total = numbers.iter().copied().try_fold(0_i64, i64::checked_add)?;
    let count = i64::try_from(numbers.len())
        .ok()
        .filter(|count| *count > 0)?;
    Some(as_float(total) / as_float(count))
}

/// The line, when there are enough readings over a long enough time.
fn fit(input: &str, window: &Window) -> Option<Fit> {
    let mut all = readings(input);
    all.sort_unstable();
    let newest = all.last()?.0;
    let start = newest.saturating_sub(window.days.saturating_mul(DAY_SECONDS));
    let recent: Vec<Reading> = all
        .into_iter()
        .filter(|reading| reading.0 >= start)
        .collect();
    let count = i64::try_from(recent.len()).ok()?;
    let (&(first, ..), &(last, used, size)) = (recent.first()?, recent.last()?);
    let span = last.checked_sub(first)?;
    if count < 2 || count < window.min_samples || span < window.min_days.saturating_mul(DAY_SECONDS)
    {
        return None;
    }
    let times: Vec<i64> = recent
        .iter()
        .map(|reading| reading.0.saturating_sub(first))
        .collect();
    let used_bytes: Vec<i64> = recent.iter().map(|reading| reading.1).collect();
    let mean_time = mean(&times)?;
    let mean_used = mean(&used_bytes)?;
    let spread = sum(times
        .iter()
        .map(|&time| (as_float(time) - mean_time).powi(2)));
    if spread == 0.0 {
        return None;
    }
    let slope =
        sum(times.iter().zip(&recent).map(|(&time, reading)| {
            (as_float(time) - mean_time) * (as_float(reading.1) - mean_used)
        })) / spread;
    Some(Fit { slope, used, size })
}

/// `int(value // DAY_SECONDS)` of Python for a value that is not negative.
fn whole_days(seconds: f64) -> Option<i64> {
    let day = as_float(DAY_SECONDS);
    let quotient = (seconds - seconds % day) / day;
    let mut days = quotient.floor();
    if quotient - days > 0.5 {
        days += 1.0;
    }
    let whole = Duration::try_from_secs_f64(days).ok()?.as_secs();
    i64::try_from(whole).ok()
}

/// Whole days until the volume is full; None when it does not grow or there is too little history.
pub(super) fn days_to_full(input: &str, window: &Window) -> Option<i64> {
    let line = fit(input, window)?;
    if line.slope.is_nan() || line.slope <= 0.0 {
        return None;
    }
    let free = line.size.saturating_sub(line.used);
    if free <= 0 {
        return Some(0);
    }
    whole_days(as_float(free) / line.slope)
}

/// The growth in percent of the size per day.
pub(super) fn growth_per_day(input: &str, window: &Window) -> Option<f64> {
    let line = fit(input, window)?;
    (line.size > 0).then(|| line.slope * 86_400.0 * 100.0 / as_float(line.size))
}
