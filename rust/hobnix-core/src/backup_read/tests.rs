use super::*;
use crate::system::fake::FakeZfs;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hobnix-br-test-{}-{number}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        fs::create_dir_all(dir.join("bulk")).unwrap();
        Tmp(dir)
    }

    fn settings(&self) -> ReadSettings {
        ReadSettings {
            state_dir: self.0.join("state"),
            roots: vec![self.0.join("bulk")],
            new_shares: NewShares::On,
            bulk: self.0.join("bulk"),
            fast: self.0.join("fast"),
            bulk_type_file: self.0.join("bulk-type"),
        }
    }

    fn state(&self, file: &str, bytes: &[u8]) {
        fs::write(self.0.join("state").join(file), bytes).unwrap();
    }

    fn folder(&self, relative: &str) {
        fs::create_dir_all(self.0.join(relative)).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn names(settings: &ReadSettings) -> Vec<String> {
    share_folders(settings)
        .into_iter()
        .map(|folder| folder.name)
        .collect()
}

fn host_with(used: &[(&str, u64)]) -> Host {
    let mut zfs = FakeZfs::default();
    for (dataset, bytes) in used {
        zfs.used.insert((*dataset).to_string(), *bytes);
    }
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_zfs(Box::new(zfs))
}

fn bytes_of(tmp: &Tmp, host: &Host, path: &Path) -> Option<u64> {
    sizes::share_bytes(host, &tmp.settings(), path).unwrap()
}

#[test]
fn lost_and_found_and_links_are_skipped() {
    let tmp = Tmp::new();
    tmp.folder("bulk/shares/docs");
    tmp.folder("bulk/shares/lost+found");
    tmp.folder("elsewhere");
    symlink(tmp.0.join("elsewhere"), tmp.0.join("bulk/shares/linked")).unwrap();
    fs::write(tmp.0.join("bulk/shares/file"), "x").unwrap();
    assert_eq!(names(&tmp.settings()), ["docs"]);
}

#[test]
fn names_come_in_byte_order_and_by_kind_then_root() {
    let tmp = Tmp::new();
    for name in ["a", "B", "doc-x", "doc"] {
        tmp.folder(&format!("bulk/shares/{name}"));
    }
    tmp.folder("bulk/sensitive/z");
    let folders = share_folders(&tmp.settings());
    let listed: Vec<(&str, &str)> = folders
        .iter()
        .map(|folder| (folder.kind.word(), folder.name.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("shares", "B"),
            ("shares", "a"),
            ("shares", "doc"),
            ("shares", "doc-x"),
            ("sensitive", "z")
        ]
    );
    let path = tmp.0.join("bulk/shares/doc");
    assert_eq!(folders.get(2).map(|folder| &folder.path), Some(&path));
}

#[test]
fn names_with_blanks_and_missing_roots_give_nothing() {
    let tmp = Tmp::new();
    tmp.folder("bulk/shares/two words");
    tmp.folder("bulk/shares/ok");
    let mut settings = tmp.settings();
    settings.roots.push(tmp.0.join("nowhere"));
    assert_eq!(names(&settings), ["ok"]);
}

#[test]
fn a_line_must_equal_the_name() {
    let tmp = Tmp::new();
    tmp.state("backup-off", b" media\nmedia\r\nmovies\nmedia-x");
    let settings = tmp.settings();
    assert!(!is_off(&settings, "media").unwrap());
    assert!(is_off(&settings, " media").unwrap());
    assert!(is_off(&settings, "media\r").unwrap());
    assert!(is_off(&settings, "media-x").unwrap());
}

#[test]
fn with_new_shares_off_the_on_list_decides() {
    let tmp = Tmp::new();
    tmp.state("backup-off", b"docs\n");
    let mut settings = tmp.settings();
    settings.new_shares = NewShares::Off;
    // no backup-on: the old rule
    assert!(is_off(&settings, "docs").unwrap());
    assert!(!is_off(&settings, "media").unwrap());
    tmp.state("backup-on", b"media\n");
    assert!(!is_off(&settings, "media").unwrap());
    assert!(is_off(&settings, "docs").unwrap());
    assert!(is_off(&settings, "fresh").unwrap());
}

#[test]
fn instances_are_trimmed_and_a_last_line_without_an_end_is_dropped() {
    let tmp = Tmp::new();
    tmp.state("backup-instances", b"  web\t\n\njellyfin\nweb\npartial");
    assert_eq!(
        instances(&tmp.settings()).unwrap(),
        ["web", "jellyfin", "web"]
    );
    assert_eq!(
        instances(&Tmp::new().settings()).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn a_list_over_four_mebibytes_is_an_error() {
    let tmp = Tmp::new();
    tmp.state("backup-instances", &vec![b'a'; (4 << 20) + 1]);
    assert!(instances(&tmp.settings()).is_err());
    assert!(share_lines(&tmp.settings(), "dc").is_err());
    tmp.state("backup-instances", &vec![b'\n'; 4 << 20]);
    assert!(instances(&tmp.settings()).unwrap().is_empty());
}

#[test]
fn the_second_field_of_the_first_line_is_the_size() {
    let tmp = Tmp::new();
    let path = tmp.0.join("bulk/shares/docs");
    let text = path.display().to_string();
    let host = host_with(&[]);
    tmp.state(
        "share-sizes",
        format!("{text}\t42\tmore\n{text}\t7\n").as_bytes(),
    );
    assert_eq!(bytes_of(&tmp, &host, &path), Some(42));
    tmp.state(
        "share-sizes",
        format!("{text}\tabc\n{text}\t7\n").as_bytes(),
    );
    assert_eq!(bytes_of(&tmp, &host, &path), None);
    tmp.state(
        "share-sizes",
        format!("{text}\t99999999999999999999999\n").as_bytes(),
    );
    assert_eq!(bytes_of(&tmp, &host, &path), None);
    tmp.state("share-sizes", format!("{text}x\t5\n{text}\n").as_bytes());
    assert_eq!(bytes_of(&tmp, &host, &path), None);
}

#[test]
fn the_dataset_follows_the_pool_and_the_layout() {
    let tmp = Tmp::new();
    let bulk = tmp.0.join("bulk/shares/docs");
    let fast = tmp.0.join("fast/shares/vm");
    let outside = PathBuf::from("/other/shares/x");
    let bulk_dataset = format!("bulk/{}", "shares/docs");
    let whole = format!("bulk/{}", outside.display());
    let host = host_with(&[(&bulk_dataset, 10), ("fast/shares/vm", 20), (&whole, 30)]);
    // no bulk-type file: zfs
    assert_eq!(bytes_of(&tmp, &host, &bulk), Some(10));
    assert_eq!(bytes_of(&tmp, &host, &fast), Some(20));
    assert_eq!(bytes_of(&tmp, &host, &outside), Some(30));
    for (layout, expected) in [("zfs\n\n", Some(10)), ("snapraid\n", None), ("", None)] {
        fs::write(tmp.0.join("bulk-type"), layout).unwrap();
        assert_eq!(bytes_of(&tmp, &host, &bulk), expected, "{layout:?}");
        assert_eq!(bytes_of(&tmp, &host, &fast), Some(20));
    }
}

#[test]
fn the_cli_words_of_a_new_shares_setting_are_checked() {
    assert_eq!(NewShares::parse("on").unwrap(), NewShares::On);
    assert_eq!(NewShares::parse("off").unwrap(), NewShares::Off);
    assert!(NewShares::parse("yes").is_err());
}

/// The tree of `fresh()` in tests/backup-read-golden.sh.
fn fresh() -> Tmp {
    let tmp = Tmp::new();
    for folder in [
        "bulk/shares/docs",
        "bulk/shares/media",
        "bulk/sensitive/immich",
    ] {
        tmp.folder(folder);
    }
    tmp.state("backup-off", b"media\n");
    tmp.state("backup-instances", b"web\njellyfin\n");
    let work = tmp.0.display();
    let sizes =
        format!("{work}/bulk/shares/docs\t5000000\n{work}/bulk/shares/media\t1200000000000\n");
    tmp.state("share-sizes", sizes.as_bytes());
    tmp
}

fn plain(text: &str, tmp: &Tmp) -> String {
    text.replace("<WORK>", &tmp.0.display().to_string())
}

#[test]
fn the_golden_shares_and_overview_lines_are_reproduced() {
    let tmp = fresh();
    let settings = tmp.settings();
    let shares = share_lines(&settings, "dc1").unwrap().join("\n") + "\n";
    // the same lines as tests/fixtures/backup-read/shares.out (the crate may not read files outside itself: the Nix build has only rust/)
    let shares_out = "share\tdocs\ton\nshare\tmedia\toff\nshare\timmich\ton\nct\tweb\ton\nct\tjellyfin\ton\nalways\tdomain controller dc1\ton\nalways\thost files\ton\n";
    assert_eq!(shares, plain(shares_out, &tmp));
    let rows = overview_rows(&host_with(&[]), &settings).unwrap();
    let overview: String = rows.iter().map(|row| overview_line(row) + "\n").collect();
    // the same lines as tests/fixtures/backup-read/overview.out
    let overview_out = "shares\tdocs\ton\t5000000\nshares\tmedia\toff\t1200000000000\nsensitive\timmich\ton\t-\nct\tweb\ton\t-\nct\tjellyfin\ton\t-\nalways\tdomain controller\ton\t-\nalways\thost files\ton\t-\n";
    assert_eq!(overview, plain(overview_out, &tmp));
}
