use super::*;
use serde_json::json;

#[test]
fn a_text_is_one_line_of_at_most_500_characters() {
    assert_eq!(one_line(Some(&json!(" a\n\tb \u{1c}c "))), "a b c");
    assert_eq!(one_line(Some(&json!("x".repeat(600)))).len(), 500);
    assert_eq!(one_line(Some(&json!("  "))), "-");
    assert_eq!(one_line(Some(&json!(3))), "-");
    assert_eq!(one_line(None), "-");
}

#[test]
fn a_repository_of_release_tags_keeps_no_history() {
    let listed = Listed {
        repository: "team".to_string(),
        index: false,
        is_official: false,
        offer: crate::system::Offer {
            package: "a".to_string(),
            entry: json!({"version": "1.0.0"}),
            unavailable: None,
            tag: Some("v1.0.0".to_string()),
        },
    };
    assert_eq!(lines_of(&listed), "history\tnone\n");
}
