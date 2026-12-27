use super::answer;

const DAY: i64 = 86_400;

fn series(used: impl Fn(i64) -> i64) -> String {
    let mut lines = Vec::new();
    for day in 0..7 {
        lines.push(format!("{}\t{}\t100", day * DAY, used(day)));
    }
    lines.join("\n") + "\n"
}

fn say(words: &[&str], input: &str) -> Option<String> {
    answer(words, input)
}

#[test]
fn a_straight_line_says_when_the_volume_is_full_and_how_fast_it_grows() {
    let input = series(|day| day * 10);
    assert_eq!(say(&["days-to-full"], &input).as_deref(), Some("4"));
    assert_eq!(
        say(&["growth-pct-per-day"], &input).as_deref(),
        Some("10.0")
    );
}

#[test]
fn there_is_no_number_without_growth_history_or_readings() {
    for input in [series(|_| 50), series(|day| 80 - day), String::new()] {
        assert_eq!(say(&["days-to-full"], &input).as_deref(), Some("-"));
    }
    let input = series(|day| day * 10);
    let words = ["days-to-full", "--min-samples", "8"];
    assert_eq!(say(&words, &input).as_deref(), Some("-"));
    let longer = ["days-to-full", "--min-days", "9"];
    assert_eq!(say(&longer, &input).as_deref(), Some("-"));
}

#[test]
fn a_full_volume_has_zero_days() {
    let input = series(|day| 94 + day);
    assert_eq!(say(&["days-to-full"], &input).as_deref(), Some("0"));
}

#[test]
fn readings_outside_the_window_and_absurd_values_do_not_break_it() {
    let input = format!("-{DAY}0000\t99\t100\n{}", series(|day| day * 10));
    assert_eq!(say(&["days-to-full"], &input).as_deref(), Some("4"));
    let huge = i64::MAX;
    let absurd = series(|day| if day == 0 { 0 } else { huge });
    assert_eq!(say(&["days-to-full"], &absurd).as_deref(), Some("-"));
    let words = ["days-to-full", "--window", "9223372036854775807"];
    assert_eq!(say(&words, &series(|day| day * 10)).as_deref(), Some("4"));
}

#[test]
fn the_wear_of_an_nvme_and_of_a_sata_disk() {
    let nvme = "Critical Warning: 0x00\nPercentage Used:    37%\n";
    assert_eq!(say(&["wear"], nvme).as_deref(), Some("37"));
    assert_eq!(
        say(&["wear"], "Percentage Used: 150%").as_deref(),
        Some("100")
    );
    let sata = "177 Wear_Leveling_Count 0x0013 088 088 000 Pre-fail Always - 132\n";
    assert_eq!(say(&["wear"], sata).as_deref(), Some("12"));
    assert_eq!(say(&["wear"], "5 Reallocated 1 100").as_deref(), Some("-"));
}

#[test]
fn the_age_of_the_cache_and_an_unknown_word() {
    let words = ["cache-age-hours", "180000", "0"];
    assert_eq!(say(&words, "").as_deref(), Some("50.0"));
    assert_eq!(
        say(&["cache-age-hours", "x", "0"], "").as_deref(),
        Some("-")
    );
    assert_eq!(say(&["something"], ""), None);
    assert_eq!(say(&[], ""), None);
}
