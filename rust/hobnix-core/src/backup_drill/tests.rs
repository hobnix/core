use super::*;
use crate::system::fake::{
    FakeKernel, FakeResticRead, FakeResticRestorer, FakeScripts, FakeSystemd,
};
use crate::system::{ResticRestorer, SystemError};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A work folder with a repository (`repo/config`), a password file and an empty `to`; removed when dropped.
struct Tmp(std::path::PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hobnix-drill-test-{}-{number}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("repo")).unwrap();
        fs::create_dir_all(dir.join("to")).unwrap();
        fs::write(dir.join("repo/config"), b"x").unwrap();
        fs::write(dir.join("pw"), b"secret").unwrap();
        Tmp(dir)
    }
    fn at(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Shared(Arc<FakeResticRestorer>);

impl ResticRestorer for Shared {
    fn restore(
        &self,
        call: &RestoreCall<'_>,
        on_line: &mut dyn FnMut(&str),
    ) -> std::result::Result<(), SystemError> {
        self.0.restore(call, on_line)
    }
}

fn host(read: FakeResticRead, restorer: &Arc<FakeResticRestorer>) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic(Box::new(read))
    .with_restic_restorer(Box::new(Shared(Arc::clone(restorer))))
}

fn listing() -> Vec<u8> {
    [
        r#"{"struct_type":"snapshot","id":"abc"}"#,
        r#"{"struct_type":"node","type":"dir","path":"/b","size":0}"#,
        r#"{"struct_type":"node","type":"file","path":"/b/empty","size":0}"#,
        r#"{"struct_type":"node","type":"file","path":"/b/one","size":3}"#,
        r#"{"struct_type":"node","type":"symlink","path":"/b/link"}"#,
        r#"{"struct_type":"node","type":"file","path":"/b/two","size":5}"#,
        r#"{"struct_type":"node","type":"file","path":"/b/three","size":7}"#,
    ]
    .join("\n")
    .into_bytes()
}

#[test]
fn pick_takes_only_files_with_data_and_each_at_most_once() {
    let tmp = Tmp::new();
    let restorer = Arc::new(FakeResticRestorer::default());
    let host = host(
        FakeResticRead {
            ls_json: listing(),
            ..FakeResticRead::default()
        },
        &restorer,
    );
    let (repo, pw) = (tmp.at("repo"), tmp.at("pw"));
    let ask = DrillRequest {
        repository: &repo,
        password_file: &pw,
    };
    let mut first = |_: usize| Some(0);
    assert_eq!(
        pick(&host, &ask, 2, &mut first).unwrap(),
        ["/b/one", "/b/two"]
    );
    let mut last = |bound: usize| Some(bound - 1);
    let mut all = pick(&host, &ask, 10, &mut last).unwrap();
    all.sort();
    assert_eq!(all, ["/b/one", "/b/three", "/b/two"]);
    let mut none = |_: usize| None;
    assert!(matches!(
        pick(&host, &ask, 1, &mut none),
        Err(Error::Refused(_))
    ));
}

#[test]
fn pick_with_no_file_is_empty_and_an_unreadable_answer_is_failed() {
    let tmp = Tmp::new();
    let restorer = Arc::new(FakeResticRestorer::default());
    let (repo, pw) = (tmp.at("repo"), tmp.at("pw"));
    let ask = DrillRequest {
        repository: &repo,
        password_file: &pw,
    };
    let mut any = |_: usize| Some(0);
    let empty = host(FakeResticRead::default(), &restorer);
    assert!(pick(&empty, &ask, 3, &mut any).unwrap().is_empty());
    let broken = host(
        FakeResticRead {
            ls_json: b"{\"type\":\"file\"\nnot json".to_vec(),
            ..FakeResticRead::default()
        },
        &restorer,
    );
    assert!(matches!(
        pick(&broken, &ask, 3, &mut any),
        Err(Error::Failed { .. })
    ));
    let failing = host(
        FakeResticRead {
            failing: true,
            ..FakeResticRead::default()
        },
        &restorer,
    );
    assert!(pick(&failing, &ask, 3, &mut any).is_err());
}

#[test]
fn restore_gives_restic_exactly_the_includes_and_refuses_a_target_with_files() {
    let tmp = Tmp::new();
    let restorer = Arc::new(FakeResticRestorer::default());
    let host = host(FakeResticRead::default(), &restorer);
    let (repo, pw, to) = (tmp.at("repo"), tmp.at("pw"), tmp.at("to"));
    let ask = DrillRequest {
        repository: &repo,
        password_file: &pw,
    };
    let picked = vec!["/b/one".to_string(), "/b/two".to_string()];
    restore(&host, &ask, &picked, &to).unwrap();
    assert_eq!(
        restorer.calls(),
        [format!(
            "restore latest --tag shares --target {} --include /b/one --include /b/two",
            to.display()
        )]
    );
    fs::write(to.join("x"), b"x").unwrap();
    assert!(matches!(
        restore(&host, &ask, &picked, &to),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        restore(&host, &ask, &[], &tmp.at("repo/none")),
        Err(Error::Refused(_))
    ));
    assert_eq!(restorer.calls().len(), 1);
}

#[test]
fn a_failing_restore_is_failed_after_restic_was_called() {
    let tmp = Tmp::new();
    let restorer = Arc::new(FakeResticRestorer {
        failing: true,
        ..FakeResticRestorer::default()
    });
    let host = host(FakeResticRead::default(), &restorer);
    let (repo, pw, to) = (tmp.at("repo"), tmp.at("pw"), tmp.at("to"));
    let ask = DrillRequest {
        repository: &repo,
        password_file: &pw,
    };
    let result = restore(&host, &ask, &["/b/one".to_string()], &to);
    assert!(matches!(result, Err(Error::Failed { .. })), "{result:?}");
    assert_eq!(restorer.calls().len(), 1);
}

#[test]
fn compare_names_each_file_and_a_missing_one_has_no_size() {
    let tmp = Tmp::new();
    let live = tmp.at("live");
    let to = tmp.at("to");
    fs::create_dir_all(&live).unwrap();
    let path = |name: &str| format!("{}/{name}", live.display());
    for (name, kept, now) in [
        ("same", "abc", Some("abc")),
        ("edited", "abc", Some("abd")),
        ("longer", "abc", Some("abcd")),
        ("deleted", "abc", None),
    ] {
        let copy = to.join(path(name).trim_start_matches('/'));
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(&copy, kept).unwrap();
        if let Some(now) = now {
            fs::write(live.join(name), now).unwrap();
        }
    }
    let picked: Vec<String> = ["same", "edited", "longer", "deleted", "never"]
        .iter()
        .map(|name| path(name))
        .collect();
    let rows = compare(&to, &picked);
    let table: Vec<String> = rows.iter().map(DrillRow::line).collect();
    assert_eq!(
        table,
        [
            format!("identical\t{}\t3", path("same")),
            format!("changed\t{}\t3", path("edited")),
            format!("changed\t{}\t3", path("longer")),
            format!("gone\t{}\t3", path("deleted")),
            format!("missing\t{}\t-", path("never")),
        ]
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.verdict == Verdict::Missing)
            .count(),
        1
    );
}

#[test]
fn compare_never_follows_a_link_and_a_folder_is_not_a_file() {
    let tmp = Tmp::new();
    let to = tmp.at("to");
    let outside = tmp.at("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"s").unwrap();
    std::os::unix::fs::symlink(&outside, to.join("via")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret"), to.join("file-link")).unwrap();
    fs::create_dir_all(to.join("dir")).unwrap();
    let rows = compare(
        &to,
        &[
            "/via/secret".to_string(),
            "/file-link".to_string(),
            "/dir".to_string(),
            "/../outside/secret".to_string(),
        ],
    );
    assert!(
        rows.iter()
            .all(|row| row.verdict == Verdict::Missing && row.size.is_none())
    );
}

#[test]
fn a_path_with_a_tab_or_line_feed_stays_one_line() {
    let row = DrillRow {
        verdict: Verdict::Gone,
        path: "/a\tb\nc\\d".to_string(),
        size: Some(1),
    };
    assert_eq!(row.line(), "gone\t/a\\tb\\nc\\\\d\t1");
}
