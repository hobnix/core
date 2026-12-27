use super::*;

fn table(text: &str) -> Table {
    text.parse().expect("toml")
}

#[test]
fn only_package_names_are_required() {
    let manifest = table("requires = [\"b\", \"Bad\", 5, \"a-1\", \"\"]");
    assert_eq!(requires_of(&manifest), "b,a-1");
    assert_eq!(requires_of(&table("requires = \"b\"")), "-");
}

#[test]
fn a_name_has_at_most_41_letters() {
    assert!(is_package_name(&"a".repeat(41)));
    assert!(!is_package_name(&"a".repeat(42)));
    assert!(!is_package_name("1a"));
}

#[test]
fn a_package_of_release_tags_takes_the_title_of_its_manifest() {
    let listed = Listed {
        repository: "team".to_string(),
        index: false,
        is_official: false,
        offer: crate::system::Offer {
            package: "a".to_string(),
            entry: serde_json::json!({"kind": "capability"}),
            unavailable: None,
            tag: Some("v1.0.0".to_string()),
        },
    };
    assert_eq!(title_of(&listed, &table("title = \"a\\tb\"")), "a b");
    assert_eq!(title_of(&listed, &table("")), "-");
}
