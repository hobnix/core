use super::*;

#[test]
fn an_acknowledgement_past_its_end_is_over_and_the_others_are_kept() {
    let text = "a\t100\t-\tann\tnote\nb\t100\t50\tbob\n\nc\t100\t200\t\nd\t100\t\t\td\ne\t1\t7";
    let acks = parse_acks(text, 100);
    assert_eq!(acks.expired, ["b"]);
    let keys: Vec<&str> = acks.acked.keys().map(String::as_str).collect();
    // the last line has no newline, so `read` does not take it; the empty `until` of d is skipped as a tab run is one separator
    assert_eq!(keys, ["a", "c", "d"]);
    assert_eq!(acks.acked["a"], ("-".to_string(), "ann".to_string()));
    assert_eq!(acks.acked["c"], ("200".to_string(), "-".to_string()));
    assert_eq!(acks.acked["d"], ("d".to_string(), "-".to_string()));
}

#[test]
fn a_time_is_the_last_number_of_a_key_and_a_text_is_no_time() {
    let since = parse_since("a\t5\na\t9\nb\tx\nc\t7");
    assert_eq!(since.get("a").map(String::as_str), Some("9"));
    assert!(!since.contains_key("b"));
    // the last line has no newline
    assert!(!since.contains_key("c"));
}

#[test]
fn the_channels_told_are_the_third_column_of_each_row_of_the_key() {
    let text = "a\t1\tntfy,mail\nb\t1\t\na\t2\tmatrix\nc\t1";
    assert_eq!(told(Some(text), "a"), "ntfy,mail\nmatrix");
    assert_eq!(told(Some(text), "b"), "-");
    assert_eq!(told(Some(text), "c"), "-");
    assert_eq!(told(Some(text), "d"), "-");
    assert_eq!(told(None, "a"), "-");
}
