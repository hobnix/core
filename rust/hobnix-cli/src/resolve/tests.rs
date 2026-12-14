use super::*;
use crate::registry;

fn rows() -> Vec<Row> {
    registry::parse(
        "user\tshare add\tshare.sh\tadd\t-\t-\n\
user\tshare <share> rename\tshare.sh\trename {1} {rest}\t-\t-\n\
user\tshare <share>\tshare.sh\tshow\t-\t-\n\
user\tdisk <disk> test\tdisk.sh\t--test {rest} {1}\t-\t-\n\
user\tct <ct> stop\tct.sh\tstop {1} {?--dry-run} {?--repo=}\t-\t-\tlong\n\
user\tip <ct> set\tip.sh\tip={rest} for={1}\t-\t-\n\
user\tplain\tplain.sh\t-\t-\t-\n",
    )
    .unwrap_or_default()
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

fn resolved<'a>(rows: &'a [Row], typed: &str) -> Option<Resolved<'a>> {
    find_row(rows, &words(typed))
}

#[test]
fn the_longest_path_wins_and_a_value_matches_any_word() {
    let rows = rows();
    let found = resolved(&rows, "share media rename x");
    assert_eq!(
        found.as_ref().map(|hit| hit.row.path.as_str()),
        Some("share <share> rename")
    );
    assert_eq!(
        found.map(|hit| (hit.consumed, hit.values)),
        Some((3, words("media")))
    );
    let shorter = resolved(&rows, "share media");
    assert_eq!(
        shorter.map(|hit| hit.row.path.as_str()),
        Some("share <share>")
    );
}

#[test]
fn a_literal_row_wins_a_tie_only_when_it_comes_first() {
    let rows = rows();
    // `share add` has the same length as `share <share>` and comes first
    assert_eq!(
        resolved(&rows, "share add").map(|hit| hit.row.path.as_str()),
        Some("share add")
    );
}

#[test]
fn nothing_matches_a_short_or_unknown_command() {
    let rows = rows();
    assert!(resolved(&rows, "").is_none());
    assert!(resolved(&rows, "nothing here").is_none());
    assert!(resolved(&rows, "disk sda").is_none());
}

#[test]
fn without_a_template_the_values_the_fixed_words_and_the_rest_follow_in_that_order() {
    let rows = rows();
    let share = resolved(&rows, "share media extra").map(|hit| (hit.row, hit.values));
    let (row, values) = share.unwrap_or_else(|| (&rows[0], Vec::new()));
    assert_eq!(
        build_args(row, &values, &words("extra")),
        words("media show extra")
    );
    let plain = resolved(&rows, "plain a b").map(|hit| hit.row);
    assert_eq!(
        plain.map(|found| build_args(found, &[], &words("a b"))),
        Some(words("a b"))
    );
}

#[test]
fn a_template_places_the_values_and_the_rest() {
    let rows = rows();
    let disk = resolved(&rows, "disk sda test short").map(|hit| (hit.row, hit.values));
    let (row, values) = disk.unwrap_or_else(|| (&rows[0], Vec::new()));
    assert_eq!(
        build_args(row, &values, &words("short")),
        words("--test short sda")
    );
}

#[test]
fn a_template_takes_the_options_it_names_only_when_they_were_typed() {
    let rows = rows();
    let stop = resolved(&rows, "ct web stop").map(|hit| (hit.row, hit.values));
    let (row, values) = stop.unwrap_or_else(|| (&rows[0], Vec::new()));
    assert_eq!(build_args(row, &values, &[]), words("stop web"));
    assert_eq!(
        build_args(row, &values, &words("--dry-run")),
        words("stop web --dry-run")
    );
    assert_eq!(
        build_args(row, &values, &words("--repo /r")),
        words("stop web --repo /r")
    );
    // an option that takes a value with none after it passes an empty word
    assert_eq!(
        build_args(row, &values, &words("--repo")),
        vec![
            "stop".to_string(),
            "web".to_string(),
            "--repo".to_string(),
            String::new()
        ]
    );
}

#[test]
fn a_token_with_a_value_inside_is_one_word() {
    let rows = rows();
    let set = resolved(&rows, "ip web set 10.0.0.5 more").map(|hit| (hit.row, hit.values));
    let (row, values) = set.unwrap_or_else(|| (&rows[0], Vec::new()));
    assert_eq!(
        build_args(row, &values, &words("10.0.0.5 more")),
        vec!["ip=10.0.0.5 more".to_string(), "for=web".to_string()]
    );
}

#[test]
fn a_template_without_rest_refuses_what_it_has_no_place_for() {
    let rows = rows();
    let stop = resolved(&rows, "ct web stop").map(|hit| hit.row);
    let row = stop.unwrap_or(&rows[0]);
    assert_eq!(extra_guard(row, &[]), Ok(()));
    assert_eq!(extra_guard(row, &words("--dry-run")), Ok(()));
    assert_eq!(extra_guard(row, &words("--repo /r")), Ok(()));
    assert_eq!(extra_guard(row, &words("--foreground")), Ok(()));
    let extra = words("--force");
    assert_eq!(extra_guard(row, &extra), Err("--force"));
    let twice = words("--repo a --repo b");
    assert_eq!(extra_guard(row, &twice), Err("--repo"));
    let bare = words("--repo");
    assert_eq!(extra_guard(row, &bare), Err("--repo"));
}

#[test]
fn a_row_with_rest_or_without_a_template_takes_anything() {
    let rows = rows();
    let any = words("--anything goes");
    let plain = resolved(&rows, "plain").map_or(&rows[0], |hit| hit.row);
    assert_eq!(extra_guard(plain, &any), Ok(()));
    let disk = resolved(&rows, "disk sda test").map_or(&rows[0], |hit| hit.row);
    assert_eq!(extra_guard(disk, &any), Ok(()));
}
