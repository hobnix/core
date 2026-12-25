//! Two places that build a temp folder with the same prefix delete each other's files when the tests run in parallel (issue #1827).
//! Every test folder comes from `hobnix_core::temp::unique_dir`; a hand-made name must have a prefix that only one place uses.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

fn sources(folder: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                sources(&path, out)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// The literal start of the name in `temp_dir().join(format!("<prefix>...`, if the line has one.
fn prefix_of(line: &str) -> Option<String> {
    let needle = ["temp_dir().join(format!(", "\""].concat();
    let (_, rest) = line.split_once(needle.as_str())?;
    let prefix: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
        .collect();
    (!prefix.is_empty()).then_some(prefix)
}

#[test]
fn no_two_places_build_a_temp_folder_with_the_same_prefix() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    sources(&root, &mut files)?;
    let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        for (number, line) in std::fs::read_to_string(&file)?.lines().enumerate() {
            if let Some(prefix) = prefix_of(line) {
                places.entry(prefix).or_default().push(format!(
                    "{}:{}",
                    file.display(),
                    number + 1
                ));
            }
        }
    }
    let shared: Vec<_> = places.iter().filter(|(_, at)| at.len() > 1).collect();
    assert!(
        shared.is_empty(),
        "temp folder prefixes used in more than one place: {shared:#?}"
    );
    Ok(())
}

#[test]
fn the_check_finds_a_prefix_and_ignores_a_name_that_is_not_literal() {
    let literal = [
        "let a = std::env::",
        "temp_dir().join(format!(",
        "\"hobnix-x-{name}\"))",
    ]
    .concat();
    assert_eq!(prefix_of(&literal).as_deref(), Some("hobnix-x-"));
    let other = ["temp_dir().join(format!(", "\"{prefix}-{}\"))"].concat();
    assert_eq!(prefix_of(&other), None);
}
