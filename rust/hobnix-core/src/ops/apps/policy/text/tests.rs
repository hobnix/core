use super::*;

#[test]
fn the_policy_line_is_read_from_the_part_above_the_first_created_block() {
    assert_eq!(
        recorded_policy("app = \"a\"\npolicy = \"pinned\"\n", "notify"),
        Some("pinned")
    );
    assert_eq!(
        recorded_policy("policy  =  \"notify\"  \r\n", "pinned"),
        Some("notify")
    );
    assert_eq!(recorded_policy("app = \"a\"\n", "pinned"), None);
    assert_eq!(
        recorded_policy("[[created]]\npolicy = \"pinned\"\n", "notify"),
        None
    );
}

#[test]
fn a_word_that_is_no_policy_gives_the_default_and_the_first_match_decides() {
    assert_eq!(
        recorded_policy("policy = \"automatic\"\npolicy = \"pinned\"\n", "notify"),
        Some("notify")
    );
    assert_eq!(
        recorded_policy("policy = \"Pinned\"\npolicy = \"pinned\"\n", "notify"),
        Some("pinned")
    );
    assert_eq!(recorded_policy("policy = \"pinned\" # x\n", "notify"), None);
}

#[test]
fn a_line_ends_where_python_ends_it() {
    assert_eq!(
        lines_with_ends("a\r\nb\rc\u{2028}d\u{85}e"),
        vec!["a\r\n", "b\r", "c\u{2028}", "d\u{85}", "e"]
    );
}
