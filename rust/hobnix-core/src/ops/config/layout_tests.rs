//! The layout against what `machine-toml.py sync` did with the same example and file (`sync.json`, made by running it).

use super::layout::{Change, LayoutError, sync};
use serde_json::Value;

#[test]
fn every_case_gives_what_the_python_tool_gave() {
    let golden: Vec<Value> = serde_json::from_str(include_str!("sync.json")).expect("golden");
    assert!(golden.len() >= 40);
    for case in &golden {
        let name = case["name"].as_str().expect("name");
        let example = case["example"].as_str().expect("example");
        let file = case["file"].as_str();
        let outcome = sync(example, file);
        if case["rc"].as_i64() != Some(0) {
            assert!(outcome.is_err(), "{name}: Python refused, here {outcome:?}");
            continue;
        }
        let found = outcome.unwrap_or_else(|error| panic!("{name}: {error}"));
        // the lines the tool prints
        let mut lines: Vec<String> = Vec::new();
        lines.extend(
            found
                .new
                .iter()
                .map(|(key, description)| format!("new\t{key}\t{description}\n")),
        );
        lines.extend(found.unknown.iter().map(|key| format!("unknown\t{key}\n")));
        lines.push(format!(
            "result\t{}\n",
            match found.result {
                Change::Same => "same",
                Change::Changed => "changed",
                Change::Created => "created",
            }
        ));
        let lines = lines.concat();
        // the tool leaves a file alone when it is the same, and with --check
        let is_check = case["extra"]
            .as_array()
            .is_some_and(|extra| !extra.is_empty());
        let written = if is_check || found.result == Change::Same {
            file.map(str::to_string)
        } else {
            Some(found.text.clone())
        };
        assert_eq!(
            lines,
            case["stdout"].as_str().expect("stdout"),
            "{name}: lines"
        );
        assert_eq!(written.as_deref(), case["after"].as_str(), "{name}: file");
    }
}

#[test]
fn a_refusal_says_what_is_wrong() {
    assert!(matches!(
        sync("# x\n\n# o\no = 1\n", Some("o = \n")),
        Err(LayoutError::FileUnparsable(_))
    ));
    assert!(matches!(
        sync("# o\no = \n", None),
        Err(LayoutError::ExampleBroken(_))
    ));
}

#[test]
fn absurd_input_does_not_panic() {
    let long = "x".repeat(1_000_000);
    assert!(sync(&format!("# {long}\no = 1\n"), Some("o = 2\n")).is_ok());
    let blanks = "\n \t\n".repeat(10_000);
    assert!(sync(&format!("# a\no = 1{blanks}# b\np = 2\n"), None).is_ok());
    assert!(sync("", Some("")).is_ok());
}
