//! The change of `machine.toml` on real files in a temporary folder.

use super::*;
use std::os::unix::fs::PermissionsExt;

fn tool(name: &str, text: &str) -> (MachineTool, PathBuf) {
    let folder = std::env::temp_dir().join(format!(
        "hobnix-machine-write-{name}-{}",
        std::process::id()
    ));
    fs::remove_dir_all(&folder).unwrap_or_default();
    fs::create_dir_all(folder.join("state")).expect("a folder");
    let file = folder.join("machine.toml");
    fs::write(&file, text).expect("written");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).expect("mode");
    let mut tool = tests::tool_for(file);
    tool.places = write::Places {
        file: folder.join("machine.toml"),
        state: folder.join("state"),
        cache: Some(folder.join("cache")),
    };
    (tool, folder)
}

#[test]
fn a_set_keeps_the_mode_leaves_a_copy_and_drops_the_answers_of_the_services() {
    let (tool, folder) = tool("set", "# a = 1\nhostName = \"box\"\n");
    fs::create_dir_all(folder.join("cache")).expect("cache");
    fs::write(folder.join("cache/answer"), "x").expect("answer");
    tool.set_value("hostName", "\"other\"", "config")
        .expect("set");
    let text = fs::read_to_string(folder.join("machine.toml")).expect("read");
    assert_eq!(text, "# a = 1\nhostName = \"other\"\n");
    let copy = fs::read_to_string(folder.join("state/machine.toml.before-config")).expect("copy");
    assert_eq!(copy, "# a = 1\nhostName = \"box\"\n");
    let mode = fs::metadata(folder.join("machine.toml"))
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o640);
    assert!(!folder.join("cache/answer").exists());
    let leftovers = fs::read_dir(&folder)
        .expect("folder")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
fn a_refused_edit_changes_nothing_and_leaves_no_copy() {
    let (tool, folder) = tool("refused", "a = 1\n");
    let error = tool.set_value("a", "oops", "config").expect_err("refused");
    assert!(matches!(error.kind(), SystemErrorKind::Refused));
    assert_eq!(
        fs::read_to_string(folder.join("machine.toml")).expect("read"),
        "a = 1\n"
    );
    assert!(!folder.join("state/machine.toml.before-config").exists());
}

#[test]
fn an_unset_of_an_option_that_is_not_there_does_nothing() {
    let (tool, folder) = tool("unset-missing", "a = 1\n");
    tool.unset_value("b", "config").expect("nothing to do");
    assert!(!folder.join("state/machine.toml.before-config").exists());
    tool.unset_value("a", "config").expect("unset");
    assert_eq!(
        fs::read_to_string(folder.join("machine.toml")).expect("read"),
        "# a = 1\n"
    );
}

#[test]
fn a_tag_that_is_not_one_word_is_refused_and_a_missing_file_is_not_found() {
    let (tool, _folder) = tool("tag", "a = 1\n");
    for tag in ["", "../x", "a b", "a/b"] {
        assert!(tool.set_value("a", "2", tag).is_err(), "{tag:?}");
    }
    let (missing, folder) = tool_without_file("missing");
    let error = missing.set_value("a", "2", "config").expect_err("no file");
    assert!(matches!(error.kind(), SystemErrorKind::NotFound));
    drop(folder);
}

fn tool_without_file(name: &str) -> (MachineTool, PathBuf) {
    let (tool, folder) = tool(name, "a = 1\n");
    fs::remove_file(folder.join("machine.toml")).expect("removed");
    (tool, folder)
}
