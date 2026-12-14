//! The console code of the first setup against `scripts/first_run.py`: normalize, hash, password rules and every redeem case with the
//! record written after it.

use super::{list, text, vectors};
use crate::auth::first_run::{self, Outcome};
use serde_json::Value;

#[test]
fn codes_normalize_and_hash_as_python() {
    let fixture = vectors();
    for case in list(&fixture["first_run"], "normalize") {
        let code = first_run::normalize(text(&case["in"]));
        assert_eq!(code.as_deref(), case["out"].as_str(), "{case}");
        assert_eq!(
            code.as_deref().map(first_run::hash).as_deref(),
            case["hash"].as_str(),
            "{case}"
        );
    }
}

#[test]
fn password_problems_say_the_python_sentences() {
    let fixture = vectors();
    for case in list(&fixture["first_run"], "password_problem") {
        assert_eq!(
            first_run::password_problem(text(&case["in"])),
            case["out"].as_str(),
            "{case}"
        );
    }
}

fn parse(field: &Value) -> Option<Value> {
    field
        .as_str()
        .map(|line| serde_json::from_str(line).expect("a JSON record"))
}

#[test]
fn redeem_answers_and_writes_as_python() {
    let fixture = vectors();
    for case in list(&fixture["first_run"], "redeem") {
        let record = parse(&case["record"]);
        let now = case["now"].as_f64().unwrap();
        let user = case["user"].as_str();
        let outcome = first_run::redeem(record.as_ref(), now, text(&case["token"]));
        let (result, got, after) = match outcome {
            Outcome::None => ("none", None, record),
            Outcome::Done => ("done", None, record),
            Outcome::Burned => ("burned", None, record),
            Outcome::Expired => ("expired", None, record),
            Outcome::Wrong {
                record: written,
                burned,
            } => {
                let word = if burned { "burned" } else { "bad" };
                (word, None, Some(Value::Object(written)))
            }
            Outcome::Good => match user {
                Some(name) => ("ok", Some(name), Some(first_run::done_record(name, now))),
                None => ("failed", None, record),
            },
        };
        assert_eq!(result, text(&case["result"]), "{case}");
        assert_eq!(got, case["got"].as_str(), "{case}");
        assert_eq!(after, parse(&case["after"]), "{case}");
    }
}
