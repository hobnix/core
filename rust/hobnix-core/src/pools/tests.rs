use super::*;
use crate::system::fake::{FakeMachine, FakePoolLayout};

fn host(machine: Option<&str>, layout: FakePoolLayout) -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        ..FakeMachine::default()
    }))
    .with_pool_layout(Box::new(layout))
}

fn rows(host: &Host) -> Vec<String> {
    pools(host)
        .expect("pools")
        .into_iter()
        .map(|pool| format!("{} {} {}", pool.name, pool.role, pool.kind))
        .collect()
}

#[test]
fn the_table_pools_gives_its_pools_by_name_and_skips_what_is_not_a_pool() {
    let text = "[pools.tank]\nrole = \"data\"\nkind = \"zfs\"\n[pools.alpha]\nrole = \"apps\"\nkind = \"snapraid\"\n[pools.bad]\nrole = \"other\"\nkind = \"zfs\"\n[pools.worse]\nrole = \"data\"\n";
    let host = host(Some(text), FakePoolLayout::default());
    assert_eq!(rows(&host), ["alpha apps snapraid", "tank data zfs"]);
    assert!(has_snapraid(&host).expect("answer"));
}

#[test]
fn an_empty_table_or_a_value_that_is_no_table_is_no_pool_and_never_the_legacy_layout() {
    for text in [
        "pools = {}\n",
        "pools = 5\n",
        "pools = \"x\"\nbulkType = \"snapraid\"\n",
    ] {
        let host = host(Some(text), FakePoolLayout::default());
        assert!(rows(&host).is_empty(), "{text}");
        assert!(!has_snapraid(&host).expect("answer"));
    }
}

#[test]
fn without_a_table_the_legacy_layout_has_bulk_and_fast_and_the_kind_of_bulktype() {
    let legacy = |machine: Option<&str>, line: Option<&str>| {
        rows(&host(
            machine,
            FakePoolLayout {
                bulk_type_line: line.map(str::to_string),
                ..FakePoolLayout::default()
            },
        ))
    };
    assert_eq!(legacy(None, None), ["bulk data zfs", "fast apps zfs"]);
    assert_eq!(
        legacy(Some("bulkType = \"snapraid\"\n"), None),
        ["bulk data snapraid", "fast apps zfs"]
    );
    assert_eq!(
        legacy(Some("bulkType = [\"snapraid\", \"zfs\"]\n"), None),
        ["bulk data snapraid", "fast apps zfs"]
    );
    // a value that is no kind is zfs, and the old file is read only when bulkType says nothing
    assert_eq!(
        legacy(Some("bulkType = \"ext4\"\n"), Some("snapraid")),
        ["bulk data zfs", "fast apps zfs"]
    );
    assert_eq!(
        legacy(Some("language = \"de\"\n"), Some("snapraid")),
        ["bulk data snapraid", "fast apps zfs"]
    );
    assert_eq!(
        legacy(None, Some("other")),
        ["bulk data zfs", "fast apps zfs"]
    );
    // a file that does not parse has no value for any key
    assert_eq!(
        legacy(Some("bulkType = = =\n"), Some("snapraid")),
        ["bulk data snapraid", "fast apps zfs"]
    );
}

#[test]
fn the_snapraid_view_is_hs_bulk_else_the_folder_of_the_pool_else_slash_bulk() {
    let text = "[pools.store]\nrole = \"data\"\nkind = \"snapraid\"\n";
    let layout = |root: &str, view: Option<&str>| FakePoolLayout {
        root: root.to_string(),
        bulk_view: view.map(str::to_string),
        ..FakePoolLayout::default()
    };
    assert_eq!(
        snap_root(&host(Some(text), layout("/mnt/p", Some("/x")))).expect("root"),
        "/x"
    );
    assert_eq!(
        snap_root(&host(Some(text), layout("/mnt/p", None))).expect("root"),
        "/mnt/p/store"
    );
    assert_eq!(
        snap_root(&host(Some(text), layout("", None))).expect("root"),
        "/store"
    );
    assert_eq!(
        snap_root(&host(None, layout("/mnt/p", None))).expect("root"),
        "/bulk"
    );
}

fn with_folders(folders: &[&str], pools_root: &str) -> FakePoolLayout {
    FakePoolLayout {
        root: pools_root.to_string(),
        folders: folders.iter().map(|folder| (*folder).to_string()).collect(),
        ..FakePoolLayout::default()
    }
}

#[test]
fn a_share_belongs_to_the_pool_whose_shares_or_sensitive_folder_holds_it() {
    let text = "[pools.tank]\nrole = \"data\"\nkind = \"zfs\"\n[pools.nvme]\nrole = \"apps\"\nkind = \"zfs\"\n";
    let layout = with_folders(&["/p/nvme/shares/apps", "/p/tank/sensitive/docs"], "/p");
    let host = host(Some(text), layout);
    assert_eq!(
        share_role(&host, "apps").expect("answer").as_deref(),
        Some("apps")
    );
    assert_eq!(
        share_role(&host, "docs").expect("answer").as_deref(),
        Some("data")
    );
    assert_eq!(share_role(&host, "none").expect("answer"), None);
}

#[test]
fn the_data_pools_are_asked_before_the_apps_pools() {
    let text = "[pools.aaa]\nrole = \"apps\"\nkind = \"zfs\"\n[pools.zzz]\nrole = \"data\"\nkind = \"zfs\"\n";
    let layout = with_folders(&["/p/aaa/shares/both", "/p/zzz/shares/both"], "/p");
    let host = host(Some(text), layout);
    assert_eq!(
        share_role(&host, "both").expect("answer").as_deref(),
        Some("data")
    );
}

#[test]
fn the_legacy_pools_use_the_folders_of_their_knobs_or_bulk_and_fast() {
    let layout = FakePoolLayout {
        fast_view: Some("/tmp/fast".to_string()),
        folders: vec![
            "/bulk/shares/media".to_string(),
            "/tmp/fast/shares/apps".to_string(),
        ],
        ..FakePoolLayout::default()
    };
    let host = host(None, layout);
    assert_eq!(
        share_role(&host, "media").expect("answer").as_deref(),
        Some("data")
    );
    assert_eq!(
        share_role(&host, "apps").expect("answer").as_deref(),
        Some("apps")
    );
}
