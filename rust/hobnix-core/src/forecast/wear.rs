//! How much of its life an SSD has used, from the text of `smartctl -A`.

/// SATA attributes whose normalised value counts down from 100.
const REMAINING: [&str; 5] = [
    "Wear_Leveling_Count",
    "Media_Wearout_Indicator",
    "SSD_Life_Left",
    "Percent_Lifetime_Remain",
    "Remaining_Lifetime_Perc",
];

/// `NVMe`: a line that starts with `Percentage Used:`, a number and a percent sign.
fn nvme(text: &str) -> Option<i64> {
    let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1));
    starts
        .filter_map(|at| text.get(at..)?.strip_prefix("Percentage Used:"))
        .find_map(|rest| {
            let rest = rest.trim_start();
            let after = rest.trim_start_matches(|character: char| character.is_ascii_digit());
            let digits = rest.get(..rest.len() - after.len())?;
            (!digits.is_empty() && after.trim_start().starts_with('%'))
                .then(|| digits.parse::<i64>().map_or(100, |used| used.min(100)))
        })
}

/// SATA: ID, name, flag, value, ... with at least ten columns.
fn sata(line: &str) -> Option<i64> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [id, name, _, value, _, _, _, _, _, _, ..] = words.as_slice() else {
        return None;
    };
    if !id.chars().all(|character| character.is_ascii_digit()) || !REMAINING.contains(name) {
        return None;
    }
    let value: i64 = value.parse().ok()?;
    (0..=100).contains(&value).then(|| 100 - value)
}

/// The percent used (0 to 100); None when the disk says nothing about it.
pub(super) fn used_percent(text: &str) -> Option<i64> {
    nvme(text).or_else(|| text.lines().find_map(sata))
}
