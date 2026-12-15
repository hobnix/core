use super::*;
use std::os::unix::fs::symlink;

fn temp(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("hobnix-parts-{tag}-{}", std::process::id()));
    if path.exists() {
        fs::remove_dir_all(&path).expect("an old folder is removed");
    }
    fs::create_dir_all(&path).expect("a folder");
    path
}

fn files_of(variables: &[(&str, &Path)]) -> PartFiles {
    PartFiles::new(&Config::from_variables(
        variables
            .iter()
            .map(|(name, value)| (*name, value.as_os_str())),
    ))
}

#[test]
fn the_folders_of_one_root_are_listed_by_name_without_hidden_ones_files_and_broken_links() {
    let root = temp("one");
    for name in ["zeta", "alpha", ".hidden"] {
        fs::create_dir_all(root.join(name)).expect("a folder");
    }
    fs::write(root.join("alpha").join("module.nix"), "").expect("a file");
    fs::write(
        root.join("alpha").join("package.toml"),
        "kind = \"capability\"\n",
    )
    .expect("a file");
    fs::write(root.join("afile"), "").expect("a file");
    symlink("alpha", root.join("linked")).expect("a link");
    symlink("nowhere", root.join("broken")).expect("a link");
    let found = files_of(&[("HS_PACKAGES_DIR", &root)])
        .folders()
        .expect("folders");
    let names: Vec<&str> = found.iter().map(|folder| folder.name.as_str()).collect();
    assert_eq!(names, ["alpha", "linked", "zeta"]);
    let alpha = found.first().expect("alpha");
    assert!(alpha.has_module_file);
    assert_eq!(
        alpha.package_toml.as_deref(),
        Some("kind = \"capability\"\n")
    );
    assert_eq!(alpha.capability_toml, None);
    assert!(!found.last().expect("zeta").has_module_file);
}

#[test]
fn a_root_that_is_not_there_has_no_folders_and_the_built_file_is_none_without_a_file() {
    let root = temp("none");
    let files = files_of(&[
        ("HS_PACKAGES_DIR", &root.join("missing")),
        ("HS_CAPABILITIES_FILE", &root.join("caps")),
    ]);
    assert!(files.folders().expect("folders").is_empty());
    assert_eq!(files.built_capabilities().expect("answer"), None);
    fs::write(root.join("caps"), "metrics\n").expect("a file");
    assert_eq!(
        files.built_capabilities().expect("answer").as_deref(),
        Some("metrics\n")
    );
}

#[test]
fn a_setting_is_the_first_line_of_its_file_else_of_its_old_file_and_on_off_become_true_false() {
    let root = temp("settings");
    let (state, etc) = (root.join("state"), root.join("etc"));
    fs::create_dir_all(state.join("settings")).expect("a folder");
    fs::create_dir_all(&etc).expect("a folder");
    let files = files_of(&[("HS_STATE_DIR", &state), ("HS_ETC_DIR", &etc)]);
    let setting = |key: &str| files.setting(key).expect("answer");
    assert_eq!(setting("dashboard"), None);
    fs::write(state.join("settings").join("dashboard"), "true\nmore\n").expect("a file");
    assert_eq!(setting("dashboard").as_deref(), Some("true"));
    // an empty file is set, to nothing
    fs::write(state.join("settings").join("empty"), "").expect("a file");
    assert_eq!(setting("empty").as_deref(), Some(""));
    // the push addresses keep their files in the state folder itself
    fs::write(state.join("notify-url"), "https://x\n").expect("a file");
    assert_eq!(setting("notifyUrl").as_deref(), Some("https://x"));
    // the old files of /etc/hs: only for the keys that have one
    fs::write(etc.join("login-message"), "on\n").expect("a file");
    fs::write(etc.join("language"), "on\n").expect("a file");
    fs::write(etc.join("dashboard"), "x\n").expect("a file");
    assert_eq!(setting("loginMessage").as_deref(), Some("true"));
    assert_eq!(setting("language").as_deref(), Some("on"));
    assert_eq!(setting("dashboard").as_deref(), Some("true"));
    fs::remove_file(state.join("settings").join("dashboard")).expect("removed");
    assert_eq!(setting("dashboard"), None);
    assert_eq!(setting("../x"), None);
    assert_eq!(setting(""), None);
}

#[test]
fn the_overlays_and_the_tables_of_capabilities_are_read_when_they_are_there() {
    let root = temp("tables");
    let (state, core) = (root.join("state"), root.join("core.tsv"));
    fs::create_dir_all(state.join("generated")).expect("a folder");
    let files = files_of(&[("HS_STATE_DIR", &state), ("HS_CAPABILITIES_TSV", &core)]);
    assert_eq!(files.overlay(Overlay::On).expect("answer"), None);
    assert!(files.switches().expect("rows").is_empty());
    fs::write(state.join("capabilities-off"), "a\n").expect("a file");
    assert_eq!(
        files.overlay(Overlay::Off).expect("answer").as_deref(),
        Some("a\n")
    );
    fs::write(
        &core,
        "# GENERATED\nad\t\tActive Directory\ndashboard\tdashboard, tiles\tD\n",
    )
    .expect("a file");
    fs::write(
        state.join("generated").join("capabilities.tsv"),
        "extra\tx\tE\n",
    )
    .expect("a file");
    let rows = files.switches().expect("rows");
    let found: Vec<(&str, &[String])> = rows
        .iter()
        .map(|row| (row.name.as_str(), row.settings.as_slice()))
        .collect();
    assert_eq!(found[1], ("ad", [].as_slice()));
    assert_eq!(found[2].1, ["dashboard".to_string(), "tiles".to_string()]);
    assert_eq!(found.last().map(|row| row.0), Some(""));
    assert!(
        found
            .iter()
            .any(|row| row.0 == "extra" && row.1 == ["x".to_string()])
    );
}
