//! `features` against what `features()` of scripts/web-serve.py answers for the same files: tests/fixtures/web-features/cases.json, made by
//! `tests/web_features_cases.py`. Each case is compared field by field.

use super::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;

#[derive(Deserialize)]
struct Case {
    name: String,
    files: HashMap<String, String>,
    env: HashMap<String, String>,
    expected: Map<String, Value>,
}

fn cases() -> Vec<Case> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/web-features/cases.json"
    );
    serde_json::from_str(&fs::read_to_string(path).expect("cases.json")).expect("cases")
}

/// The files of a case in a folder of their own; the folder.
fn lay_out(case: &Case, index: usize) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("hobnixd-features-{}-{index}", std::process::id()));
    fs::remove_dir_all(&root).unwrap_or_default();
    fs::create_dir_all(root.join("packages")).unwrap();
    for (name, text) in &case.files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    root
}

fn built(case: &Case, root: &Path) -> Value {
    let env: HashMap<String, String> = case
        .env
        .iter()
        .map(|(name, value)| {
            (
                name.clone(),
                value.replace("{root}", &root.display().to_string()),
            )
        })
        .collect();
    let var = |name: &str| env.get(name).cloned();
    let state = PathBuf::from(&env["HS_STATE_DIR"]);
    let page = PagePlaces::from_vars(var, &state);
    let mut settings = FeatureSettings::from_vars(var);
    settings.hostname = Some(case.files["hostname"].trim_end_matches('\n').to_owned());
    settings.build(&page)
}

#[test]
fn every_field_is_what_web_serve_py_answers() {
    let cases = cases();
    assert!(cases.len() > 15);
    for (index, case) in cases.iter().enumerate() {
        let root = lay_out(case, index);
        let Value::Object(got) = built(case, &root) else {
            panic!("{}: features is no object", case.name);
        };
        for (field, want) in &case.expected {
            assert_eq!(got.get(field), Some(want), "{}: {field}", case.name);
        }
        let mut fields: Vec<&String> = got.keys().collect();
        fields.sort();
        let mut wanted: Vec<&String> = case.expected.keys().collect();
        wanted.sort();
        assert_eq!(fields, wanted, "{}: the fields", case.name);
        fs::remove_dir_all(&root).unwrap_or_default();
    }
}

#[test]
fn the_pool_names_are_those_of_pool_name() {
    for name in ["a", "bulk", "data1", "a23456789012"] {
        assert!(is_pool_name(name), "{name}");
    }
    for name in ["", "1a", "Upper", "a2345678901234", "a-b", "é"] {
        assert!(!is_pool_name(name), "{name}");
    }
}

#[test]
fn the_package_parts_are_empty_until_the_registry_is_in_rust() {
    let page = PagePlaces::from_vars(|_| None, Path::new("/nonexistent-hobnix"));
    let features = FeatureSettings::from_vars(|_| None).build(&page);
    assert_eq!(features["extensions"], json!([]));
    assert_eq!(features["slots"], json!([]));
}
