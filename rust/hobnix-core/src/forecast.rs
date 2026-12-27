//! The maths of the capacity check (hobnix/core#1267): the work of scripts/forecast.py, with the same words, the same input and the same
//! text as the answer. It touches nothing: the readings and the `smartctl` output come in as text. The script stays for a system without
//! this build (ADR 0035 item 10); tests/forecast-rust.sh compares the two.

mod trend;
mod wear;

#[cfg(test)]
mod tests;

use std::time::Duration;

use trend::Window;

/// What the answer is when there is no number.
const NONE: &str = "-";

/// Whether `word` is one of the forecasts.
#[must_use]
pub fn knows(word: &str) -> bool {
    matches!(
        word,
        "days-to-full" | "growth-pct-per-day" | "wear" | "cache-age-hours"
    )
}

/// The line `forecast.py <words>` prints for this input, without the newline; None when the first word is unknown.
#[must_use]
pub fn answer(words: &[&str], input: &str) -> Option<String> {
    let (word, options) = words.split_first()?;
    let text = match *word {
        "days-to-full" => {
            trend::days_to_full(input, &Window::from_options(options)).map(|days| days.to_string())
        }
        "growth-pct-per-day" => trend::growth_per_day(input, &Window::from_options(options))
            .map(|growth| format!("{growth:.1}")),
        "wear" => wear::used_percent(input).map(|percent| percent.to_string()),
        "cache-age-hours" => cache_age_hours(options),
        _ => return None,
    };
    Some(text.unwrap_or_else(|| NONE.to_string()))
}

/// A whole number as Python's `int()` reads a word (without the underscores).
fn whole_number(text: &str) -> Option<i64> {
    text.trim().parse().ok()
}

/// A whole number as a float, rounded to the nearest one.
fn as_float(number: i64) -> f64 {
    let magnitude = Duration::from_secs(number.unsigned_abs()).as_secs_f64();
    if number < 0 { -magnitude } else { magnitude }
}

fn cache_age_hours(options: &[&str]) -> Option<String> {
    let [now, oldest, ..] = options else {
        return None;
    };
    let waited = whole_number(now)?.checked_sub(whole_number(oldest)?)?;
    Some(format!("{:.1}", as_float(waited) / 3600.0))
}
