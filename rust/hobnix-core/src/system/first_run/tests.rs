//! The file of the first setup, in a temporary folder.

use super::*;
use std::os::unix::fs::PermissionsExt;

fn adapter(folder: &Path) -> FirstRunFile {
    FirstRunFile {
        path: Some(folder.join("first-run.json")),
    }
}

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("hobnix-first-run-{name}-{}", std::process::id()));
    fs::remove_dir_all(&path).unwrap_or_default();
    fs::create_dir_all(&path).expect("a folder");
    path
}

fn put(folder: &Path, text: &str) {
    fs::write(folder.join("first-run.json"), text).expect("written");
}

#[test]
fn the_wizard_state_is_read_as_first_run_py_reads_it() {
    let places = folder("read");
    let tool = adapter(&places);
    let cases = [
        ("", Wizard::None),
        ("not json", Wizard::None),
        ("[]", Wizard::None),
        (r#"{"state":"other"}"#, Wizard::None),
        (r#"{"state":"pending"}"#, Wizard::None),
        (r#"{"state":"done"}"#, Wizard::Done),
        (r#"{"state":"done","wizard":"open"}"#, Wizard::Open),
        (r#"{"state":"done","wizard":"done"}"#, Wizard::Done),
        (r#"{"state":"done","wizard":"strange"}"#, Wizard::Done),
        (r#"{"state":"done","wizard":5}"#, Wizard::Done),
    ];
    for (text, expected) in cases {
        put(&places, text);
        assert_eq!(tool.wizard().expect("read"), expected, "{text}");
    }
    fs::remove_file(places.join("first-run.json")).expect("removed");
    assert_eq!(tool.wizard().expect("read"), Wizard::None);
}

#[test]
fn closing_keeps_every_other_field_and_the_mode() {
    let places = folder("close");
    let tool = adapter(&places);
    put(
        &places,
        r#"{"state":"done","user":"adminuser","done":1.5,"wizard":"open"}"#,
    );
    assert!(tool.close_wizard().expect("closed"));
    let text = fs::read_to_string(places.join("first-run.json")).expect("read");
    let record: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(record["wizard"], "done");
    assert_eq!(record["user"], "adminuser");
    assert_eq!(record["done"], 1.5);
    let mode = fs::metadata(places.join("first-run.json"))
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!tool.close_wizard().expect("again"), "idempotent");
    let leftovers = fs::read_dir(&places)
        .expect("folder")
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".first-run-")
        })
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
fn a_record_that_is_not_open_is_left_alone() {
    let places = folder("alone");
    let tool = adapter(&places);
    for text in [
        r#"{"state":"pending","fails":2}"#,
        r#"{"state":"done","wizard":"done"}"#,
        "garbage",
    ] {
        put(&places, text);
        assert!(!tool.close_wizard().expect("nothing to do"), "{text}");
        assert_eq!(
            fs::read_to_string(places.join("first-run.json")).expect("read"),
            text
        );
    }
}

#[test]
fn a_server_without_a_file_has_no_wizard() {
    let tool = FirstRunFile { path: None };
    assert_eq!(tool.wizard().expect("read"), Wizard::None);
    assert!(!tool.close_wizard().expect("nothing"));
}

#[test]
fn the_file_is_named_by_the_variable_or_the_state_folder() {
    let named = |variables: &[(&str, &str)]| {
        Config::from_variables(variables.iter().copied()).first_run_file()
    };
    assert_eq!(
        named(&[]),
        Some(PathBuf::from("/var/lib/hs/first-run.json"))
    );
    assert_eq!(
        named(&[("HS_STATE_DIR", "/s")]),
        Some(PathBuf::from("/s/first-run.json"))
    );
    assert_eq!(
        named(&[("HS_FIRST_RUN_FILE", "/x.json")]),
        Some(PathBuf::from("/x.json"))
    );
    assert_eq!(named(&[("HS_FIRST_RUN_FILE", "")]), None);
}
