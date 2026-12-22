//! Small recorded outputs of `lsblk -J -o PATH,FSTYPE,LABEL,MOUNTPOINTS`; tests/backup-init.sh runs the same shapes through the old jq program.

use super::*;
use crate::system::fake::{FakeDiskTree, FakeKernel, FakeScripts, FakeSystemd};

fn verdict(json: &str) -> DiskVerdict {
    judge(json.as_bytes()).unwrap_or_else(|_| in_use("unreadable"))
}

fn in_use(paths: &str) -> DiskVerdict {
    DiskVerdict::InUse(paths.to_string())
}

#[test]
fn a_blank_disk_and_a_plain_partition_are_free() {
    assert_eq!(
        verdict(
            r#"{"blockdevices":[{"path":"/dev/sdb","fstype":null,"label":null,"mountpoints":[null]}]}"#
        ),
        DiskVerdict::Free
    );
    assert_eq!(
        verdict(
            r#"{"blockdevices":[{"path":"/dev/sdb","fstype":null,"label":null,"mountpoints":[null],"children":[{"path":"/dev/sdb1","fstype":"ext4","label":"old","mountpoints":[null]}]}]}"#
        ),
        DiskVerdict::Free
    );
}

#[test]
fn a_mounted_child_refuses_with_its_path() {
    let json = r#"{"blockdevices":[{"path":"/dev/sdb","fstype":null,"label":null,"mountpoints":[null],"children":[{"path":"/dev/sdb1","fstype":"ext4","label":null,"mountpoints":["/mnt/x"]}]}]}"#;
    assert_eq!(verdict(json), in_use("/dev/sdb1"));
}

#[test]
fn the_members_and_swap_refuse() {
    for fstype in ["zfs_member", "linux_raid_member", "swap", "LVM2_member"] {
        let json = format!(
            r#"{{"blockdevices":[{{"path":"/dev/sdb","fstype":"{fstype}","label":null,"mountpoints":[null]}}]}}"#
        );
        assert_eq!(verdict(&json), in_use("/dev/sdb"), "{fstype}");
    }
    let json = r#"{"blockdevices":[{"path":"/dev/sdb","fstype":"zfs_member2","label":null,"mountpoints":[null]}]}"#;
    assert_eq!(verdict(json), DiskVerdict::Free);
}

#[test]
fn a_pool_label_refuses_but_only_at_the_start() {
    let label = |text: &str| {
        verdict(&format!(
            r#"{{"blockdevices":[{{"path":"/dev/sdb","fstype":"ext4","label":"{text}","mountpoints":[null]}}]}}"#
        ))
    };
    assert_eq!(label("bulk-data-1"), in_use("/dev/sdb"));
    assert_eq!(label("bulk-parity-2"), in_use("/dev/sdb"));
    assert_eq!(label("bulk-data"), DiskVerdict::Free);
    assert_eq!(label("my-bulk-data-1"), DiskVerdict::Free);
    assert_eq!(label("bulk-other-1"), DiskVerdict::Free);
}

#[test]
fn the_paths_come_in_tree_order_joined_by_a_space() {
    let json = r#"{"blockdevices":[{"path":"/dev/sdb","fstype":"swap","label":null,"mountpoints":["[SWAP]"],"children":[
        {"path":"/dev/sdb1","fstype":"ext4","label":null,"mountpoints":["/a"],"children":[{"path":"/dev/sdb1p","fstype":null,"label":"bulk-data-9","mountpoints":[null]}]},
        {"path":"/dev/sdb2","fstype":null,"label":null,"mountpoints":[null]},
        {"path":"/dev/sdb3","fstype":"LVM2_member","label":null,"mountpoints":[null]}]}]}"#;
    assert_eq!(
        verdict(json),
        in_use("/dev/sdb /dev/sdb1 /dev/sdb1p /dev/sdb3")
    );
}

#[test]
fn odd_but_readable_shapes_follow_jq() {
    assert_eq!(verdict(r#"{"blockdevices":[]}"#), DiskVerdict::Free);
    assert_eq!(verdict(r#"{"blockdevices":[null]}"#), DiskVerdict::Free);
    assert_eq!(
        verdict(r#"{"blockdevices":[{"path":"/dev/sdb","children":null}]}"#),
        DiskVerdict::Free
    );
    assert_eq!(
        verdict(r#"{"blockdevices":[{"path":"/dev/sdb","mountpoints":[]}]}"#),
        DiskVerdict::Free
    );
    // a refused node without a path joins to nothing: jq prints an empty string and the old check lets it pass
    assert_eq!(
        verdict(r#"{"blockdevices":[{"fstype":"swap"}]}"#),
        DiskVerdict::Free
    );
}

#[test]
fn an_unreadable_answer_is_an_error_for_the_old_check_to_take_over() {
    for text in [
        "",
        "{",
        "[]",
        "{}",
        r#"{"blockdevices":null}"#,
        r#"{"blockdevices":["x"]}"#,
        r#"{"blockdevices":[{"children":[3]}]}"#,
    ] {
        assert!(judge(text.as_bytes()).is_err(), "{text}");
    }
}

#[test]
fn the_lines_are_ok_and_refused_with_a_tab() {
    assert_eq!(verdict_line(&DiskVerdict::Free), "ok");
    assert_eq!(
        verdict_line(&in_use("/dev/a /dev/b")),
        "refused\t/dev/a /dev/b"
    );
}

fn fake_host() -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
}

#[test]
fn a_failing_lsblk_is_an_error() {
    let failing = fake_host().with_disk_tree(Box::new(FakeDiskTree::default()));
    assert!(check(&failing, Path::new("/dev/sdb")).is_err());
    let working = fake_host().with_disk_tree(Box::new(FakeDiskTree {
        answer: Some(r#"{"blockdevices":[{"path":"/dev/sdb","fstype":"swap"}]}"#.into()),
    }));
    assert_eq!(
        check(&working, Path::new("/dev/sdb")).ok(),
        Some(in_use("/dev/sdb"))
    );
}
