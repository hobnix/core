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
