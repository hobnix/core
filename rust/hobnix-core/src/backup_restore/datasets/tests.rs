use super::*;
use crate::system::fake::{FakeKernel, FakeResticRead, FakeScripts, FakeSystemd, FakeZfs};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A bulk folder with the share folders of the disk, and the layout file.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "hobnix-bdatasets-test-{}-{number}",
            std::process::id()
        ));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bulk/shares")).unwrap();
        fs::create_dir_all(dir.join("bulk/sensitive")).unwrap();
        Tmp(dir)
    }

    fn bulk(&self) -> String {
        self.0.join("bulk").to_string_lossy().into_owned()
    }

    fn layout(&self) -> PathBuf {
        self.0.join("bulk-type")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn host(ls: Option<(&str, &str)>, zfs: FakeZfs, failing: bool) -> Host {
    let ls: BTreeMap<(String, String), Vec<u8>> = ls
        .map(|(path, text)| {
            (
                ("latest".to_string(), path.to_string()),
                text.as_bytes().to_vec(),
            )
        })
        .into_iter()
        .collect();
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic(Box::new(FakeResticRead {
        ls,
        failing,
        ..FakeResticRead::default()
    }))
    .with_zfs(Box::new(zfs))
}

fn plan_for(tmp: &Tmp, host: &Host, tag: &str, path: &str) -> Result<Option<Vec<DatasetStep>>> {
    let layout = tmp.layout();
    let bulk = tmp.bulk();
    plan(
        host,
        &DatasetRequest {
            repository: Path::new("/r"),
            password_file: Path::new("/p"),
            snapshot: "latest",
            tag,
            path,
            bulk: &bulk,
            bulk_type_file: &layout,
        },
    )
}

fn listing(tmp: &Tmp, folder: &str, names: &[&str]) -> String {
    let mut text = format!(
        "snapshot 1234abcd of [{0}] filtered by [{0}/{folder}] at 2026-10-20 04:00:01 +0000 UTC):\n\n{0}/{folder}\n",
        tmp.bulk()
    );
    for name in names {
        writeln!(text, "{}/{folder}/{name}", tmp.bulk()).unwrap();
    }
    text
}

fn create(name: &str) -> DatasetStep {
    DatasetStep::Create(format!("bulk/shares/{name}"))
}

#[test]
fn the_parent_folder_creates_the_missing_valid_names_only() {
    let tmp = Tmp::new();
    fs::create_dir_all(tmp.0.join("bulk/shares/full")).unwrap();
    fs::write(tmp.0.join("bulk/shares/full/file"), "x").unwrap();
    fs::create_dir_all(tmp.0.join("bulk/shares/empty")).unwrap();
    let mut text = listing(
        &tmp,
        "shares",
        &[
            "docs",
            "docs/a.txt",
            "old",
            "old.deleted-2026-01-01",
            "lost+found",
            "global",
            "Shares",
            "HOMES",
            "Printers",
            "sensitive",
            "full",
            "empty",
            "fine",
            "fine",
        ],
    );
    text.push_str("/other/shares/zzz\n");
    let zfs = FakeZfs {
        datasets: ["bulk/shares/fine".to_string()].into(),
        ..FakeZfs::default()
    };
    let host = host(Some((&format!("{}/shares", tmp.bulk()), &text)), zfs, false);
    let got = plan_for(&tmp, &host, "shares", &format!("{}/shares/", tmp.bulk()))
        .unwrap()
        .unwrap();
    assert_eq!(
        got,
        [
            create("docs"),
            create("old"),
            DatasetStep::Skip(format!("{}/shares/full", tmp.bulk())),
            create("empty"),
        ]
    );
    assert_eq!(
        plan_lines(Some(&got))[2],
        format!("skip\t{}/shares/full", tmp.bulk())
    );
}

#[test]
fn one_share_is_asked_without_a_listing_and_a_deeper_path_is_none() {
    let tmp = Tmp::new();
    let host = host(None, FakeZfs::default(), true);
    let one = plan_for(
        &tmp,
        &host,
        "shares",
        &format!("{}/shares/solo", tmp.bulk()),
    );
    assert_eq!(one.unwrap(), Some(vec![create("solo")]));
    let sensitive = plan_for(
        &tmp,
        &host,
        "shares",
        &format!("{}/sensitive/vault", tmp.bulk()),
    );
    assert_eq!(
        sensitive.unwrap(),
        Some(vec![DatasetStep::Create(
            "bulk/sensitive/vault".to_string()
        )])
    );
    for path in [
        format!("{}/shares/solo/deeper", tmp.bulk()),
        format!("{}/other", tmp.bulk()),
        format!("{}/sharesx", tmp.bulk()),
        "/etc".to_string(),
    ] {
        assert_eq!(
            plan_for(&tmp, &host, "shares", &path).unwrap(),
            None,
            "{path}"
        );
    }
    let reserved = plan_for(
        &tmp,
        &host,
        "shares",
        &format!("{}/shares/Global", tmp.bulk()),
    );
    assert_eq!(reserved.unwrap(), Some(Vec::new()));
}

#[test]
fn another_tag_snapraid_or_no_zfs_is_none() {
    let tmp = Tmp::new();
    let path = format!("{}/shares/solo", tmp.bulk());
    let host_zfs = host(None, FakeZfs::default(), false);
    assert_eq!(plan_for(&tmp, &host_zfs, "host", &path).unwrap(), None);
    fs::write(tmp.layout(), "snapraid\n").unwrap();
    assert_eq!(plan_for(&tmp, &host_zfs, "shares", &path).unwrap(), None);
    fs::write(tmp.layout(), "zfs\n").unwrap();
    assert!(
        plan_for(&tmp, &host_zfs, "shares", &path)
            .unwrap()
            .is_some()
    );
    fs::write(tmp.layout(), "").unwrap();
    assert!(
        plan_for(&tmp, &host_zfs, "shares", &path)
            .unwrap()
            .is_some()
    );
    let without = host(
        None,
        FakeZfs {
            missing: true,
            ..FakeZfs::default()
        },
        false,
    );
    assert_eq!(plan_for(&tmp, &without, "shares", &path).unwrap(), None);
    assert_eq!(plan_lines(None), ["none"]);
}

#[test]
fn what_the_old_code_could_not_do_is_an_error() {
    let tmp = Tmp::new();
    let parent = format!("{}/shares", tmp.bulk());
    let failing = host(None, FakeZfs::default(), true);
    assert!(plan_for(&tmp, &failing, "shares", &parent).is_err());
    let odd = listing(&tmp, "shares", &["a\tb"]);
    let host_odd = host(Some((&parent, &odd)), FakeZfs::default(), false);
    assert!(plan_for(&tmp, &host_odd, "shares", &parent).is_err());
}
