use super::*;
use hobnix_core::system::fake::FakeLookups;
use std::fs;

fn folder(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("hobnix-values-{}-{name}", std::process::id()));
    fs::remove_dir_all(&path).unwrap_or_default();
    path
}

fn config(path: &Path) -> Config {
    Config::from_variables([
        (
            "HS_COMPLETE_DIR",
            path.join("cache").to_string_lossy().into_owned(),
        ),
        ("HS_BULK", path.join("bulk").to_string_lossy().into_owned()),
        (
            "HS_STATE_DIR",
            path.join("state").to_string_lossy().into_owned(),
        ),
        (
            "HS_CAPABILITIES_FILE",
            path.join("none").to_string_lossy().into_owned(),
        ),
    ])
}

fn lookups() -> FakeLookups {
    FakeLookups {
        pools: vec!["bulk".into(), "tank".into()],
        instances: vec!["web".into(), "db".into()],
        users: vec!["ann".into()],
        groups: vec!["family".into()],
        disks: vec!["ata-one".into()],
    }
}

#[test]
fn a_list_is_asked_for_once_and_kept_for_the_next_call() {
    let path = folder("kept");
    let config = config(&path);
    assert_eq!(of(&config, &lookups(), &[], "<ct>"), "web\ndb\n");
    // the fake now says something else, the cache still holds the first answer
    let other = FakeLookups {
        instances: vec!["other".into()],
        ..lookups()
    };
    assert_eq!(of(&config, &other, &[], "<ct>"), "web\ndb\n");
    assert_eq!(
        fs::read_to_string(path.join("cache/cts")).unwrap_or_default(),
        "web\ndb\n"
    );
    fs::remove_dir_all(&path).unwrap_or_default();
}

#[test]
fn the_shares_of_both_folders_are_sorted_without_repeats_and_hidden_names_are_left_out() {
    let path = folder("shares");
    fs::create_dir_all(path.join("bulk/shares/media")).unwrap_or_default();
    fs::create_dir_all(path.join("bulk/shares/.hidden")).unwrap_or_default();
    fs::create_dir_all(path.join("bulk/sensitive/docs")).unwrap_or_default();
    fs::create_dir_all(path.join("bulk/sensitive/media")).unwrap_or_default();
    assert_eq!(
        of(&config(&path), &lookups(), &[], "<share>"),
        "docs\nmedia\n"
    );
    fs::remove_dir_all(&path).unwrap_or_default();
}

#[test]
fn packages_and_other_lists_are_printed_and_an_unknown_placeholder_prints_nothing() {
    let path = folder("others");
    let config = config(&path);
    let packages = vec!["games".to_string(), "twin".to_string()];
    assert_eq!(
        of(&config, &lookups(), &packages, "<package>"),
        "games\ntwin\n"
    );
    assert_eq!(of(&config, &lookups(), &[], "<pool>"), "bulk\ntank\n");
    assert_eq!(of(&config, &lookups(), &[], "<user>"), "ann\n");
    assert_eq!(of(&config, &lookups(), &[], "<group>"), "family\n");
    assert_eq!(of(&config, &lookups(), &[], "<disk>"), "ata-one\n");
    assert_eq!(of(&config, &lookups(), &[], "<name>"), "");
    fs::remove_dir_all(&path).unwrap_or_default();
}
