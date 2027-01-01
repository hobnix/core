use super::*;
use crate::temp::unique_dir;

fn record(version: &str, commit: &str) -> PackageRecord {
    PackageRecord {
        version: version.to_string(),
        repository: "official".to_string(),
        commit: commit.to_string(),
        tag: format!("v{version}"),
    }
}

fn install(store: &PackageStoreFiles, name: &str, new: &PackageRecord) {
    store.clear_staging(name).expect("staging");
    fs::create_dir(store.staging_folder(name)).expect("copy");
    store.put_in_place(name, new).expect("in place");
}

#[test]
fn a_second_install_keeps_the_first_copy_and_what_was_applied() {
    let folder = unique_dir("package-store");
    let store = PackageStoreFiles {
        allows_local: false,
        packages: folder.join("packages"),
        events: folder.join("events"),
    };
    let first = "a".repeat(40);
    install(&store, "files", &record("1.0.0", &first));
    let file = store.packages.join("installed.toml");
    let applied = fs::read_to_string(&file).expect("record").replace(
        "version = \"1.0.0\"\n",
        "version = \"1.0.0\"\napplied = \"1.0.0\"\n",
    );
    fs::write(&file, applied).expect("applied");
    install(&store, "files", &record("1.1.0", &"b".repeat(40)));

    assert_eq!(
        fs::read_to_string(&file).expect("record"),
        format!(
            "[package.files]\nversion = \"1.1.0\"\napplied = \"1.0.0\"\nrepo = \"official\"\ncommit = \"{}\"\ntag = \"v1.1.0\"\n\n",
            "b".repeat(40)
        )
    );
    assert!(store.packages.join("previous/files@aaaaaaaaaaaa").is_dir());
    assert!(store.packages.join("previous/files.entry.json").is_file());
    assert_eq!(
        store.installed_from("files").expect("source"),
        Some("official".to_string())
    );
    remove_all(&folder);
}

#[test]
fn no_events_removes_the_file() {
    let folder = unique_dir("package-events");
    let store = PackageStoreFiles {
        allows_local: false,
        packages: folder.join("packages"),
        events: folder.join("events"),
    };
    store
        .write_events("files", Some("line\n"))
        .expect("written");
    assert!(store.events.join("files.tsv").is_file());
    store.write_events("files", None).expect("removed");
    store
        .write_events("files", None)
        .expect("nothing to remove");
    assert!(!store.events.join("files.tsv").exists());
    remove_all(&folder);
}
