//! The editor against what `scripts/machine-toml.py` did with the same file and the same words: `golden.json` holds, for each case, the file
//! the Python tool left (and its exit code), made by running it. A case the tool refused leaves the file as it was.

use super::*;
use serde_json::Value as Json;

const GOLDEN: &str = include_str!("../golden.json");

fn word<'a>(case: &'a Json, name: &str) -> &'a str {
    case[name].as_str().unwrap_or_default()
}

#[test]
fn every_case_gives_the_file_the_python_tool_gave() {
    let cases: Vec<Json> = serde_json::from_str(GOLDEN).expect("the golden file");
    assert!(cases.len() >= 40);
    for case in &cases {
        let name = word(case, "name");
        let (text, key) = (word(case, "text"), word(case, "key"));
        let outcome = if word(case, "verb") == "set" {
            set_text(text, key, word(case, "raw")).map(Some)
        } else {
            unset_text(text, key)
        };
        let refused = case["rc"].as_i64() != Some(0);
        assert_eq!(outcome.is_err(), refused, "{name}: {outcome:?}");
        let after = outcome.ok().flatten().unwrap_or_else(|| text.to_string());
        assert_eq!(after, word(case, "after"), "{name}");
    }
}

#[test]
fn a_refusal_names_what_is_wrong() {
    assert_eq!(
        set_text("", "a.b", "1"),
        Err(EditError::NotAKey("a.b".to_string()))
    );
    assert!(matches!(
        set_text("", "a", "oops"),
        Err(EditError::NotAValue(_))
    ));
    assert!(matches!(
        set_text("a = \n", "a", "1"),
        Err(EditError::FileUnparsable(_))
    ));
    assert_eq!(set_text("", "a", "2026-01-01"), Err(EditError::CannotWrite));
    // a list over several lines cannot be commented out by its first line alone
    let long = "a = [\"a-very-long-capability-name-of-more-than-forty-chars\"]\n";
    assert!(matches!(
        unset_text(long, "a"),
        Err(EditError::WouldNotParse(_))
    ));
}

#[test]
fn absurd_input_is_refused_or_written_without_a_panic() {
    let long_key = "a".repeat(10_000);
    assert!(set_text("", &long_key, "1").is_ok());
    let deep = format!("{}1{}", "[".repeat(2_000), "]".repeat(2_000));
    let _outcome = set_text("", "a", &deep);
    assert!(set_text("a = [", "a", "1").is_err());
    assert!(set_text("", "a", &format!("\"{}\"", "x".repeat(1_000_000))).is_ok());
}
