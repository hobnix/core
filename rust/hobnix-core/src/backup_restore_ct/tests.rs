use super::*;
use crate::system::fake::{
    FakeKernel, FakeResticRead, FakeResticRestorer, FakeScripts, FakeSystemd,
};
use crate::system::{ResticRestorer, RestoreCall, SystemError};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const ID_A: &str = "aaaaaaaa11111111";
const ID_B: &str = "bbbbbbbb22222222";
const ID_C: &str = "cccccccc33333333";

fn base_host() -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
}

fn plan_of(snapshots: &str, stats: &str, failing: bool) -> Result<Option<Plan>> {
    let host = base_host().with_restic(Box::new(FakeResticRead {
        snapshots: snapshots.into(),
        restore_size: stats.into(),
        failing,
        ..FakeResticRead::default()
    }));
    plan(&host, Path::new("/r"), Path::new("/p"), "web")
}

#[test]
fn the_newest_partial_snapshot_wins() {
    let snapshots = format!(
        r#"[{{"id":"{ID_A}","time":"2026-01-01T10:00:00Z","tags":["ct:web","partial"]}},
            {{"id":"{ID_C}","time":"2026-03-01T10:00:00Z","tags":["partial","ct:web"]}},
            {{"id":"{ID_B}","time":"2026-02-01T10:00:00Z","tags":["ct:web","partial"]}}]"#
    );
    let got = plan_of(&snapshots, r#"{"total_size":4096}"#, false).unwrap();
    assert_eq!(
        got,
        Some(Plan {
            snapshot: ID_C.into(),
            size: Some(4096)
        })
    );
    assert_eq!(
        plan_lines(got.as_ref()),
        [format!("snapshot\t{ID_C}"), "size\t4096".to_string()]
    );
}

#[test]
fn equal_times_take_the_later_one_in_the_list() {
    let snapshots = format!(
        r#"[{{"id":"{ID_A}","time":"2026-01-01T10:00:00Z","tags":["partial"]}},
            {{"id":"{ID_B}","time":"2026-01-01T10:00:00Z","tags":["partial"]}}]"#
    );
    let got = plan_of(&snapshots, "{}", false).unwrap().unwrap();
    assert_eq!(got.snapshot, ID_B);
}

#[test]
fn none_without_a_snapshot_or_when_the_newest_is_not_partial() {
    assert_eq!(plan_of("[]", "{}", false).unwrap(), None);
    assert_eq!(plan_lines(None), ["none"]);
    // the newest is a whole backup: an older partial one is not looked for (as the old jq)
    let snapshots = format!(
        r#"[{{"id":"{ID_A}","time":"2026-01-01T10:00:00Z","tags":["ct:web","partial"]}},
            {{"id":"{ID_B}","time":"2026-02-01T10:00:00Z","tags":["ct:web"]}}]"#
    );
    assert_eq!(plan_of(&snapshots, "{}", false).unwrap(), None);
    let untagged = format!(r#"[{{"id":"{ID_A}","time":"2026-01-01T10:00:00Z"}}]"#);
    assert_eq!(plan_of(&untagged, "{}", false).unwrap(), None);
}

#[test]
fn a_size_restic_cannot_give_is_a_dash() {
    let snapshots =
        format!(r#"[{{"id":"{ID_A}","time":"2026-01-01T10:00:00Z","tags":["partial"]}}]"#);
    for stats in ["", "{}", r#"{"total_size":"7"}"#, "["] {
        let got = plan_of(&snapshots, stats, false).unwrap().unwrap();
        assert_eq!(got.size, None, "{stats}");
        assert_eq!(plan_lines(Some(&got))[1], "size\t-");
    }
}

#[test]
fn an_odd_list_or_a_failing_restic_is_a_failure() {
    for snapshots in [
        "{}",
        "[",
        "",
        "[1]",
        r#"[{"id":"x","time":"t","tags":["partial"]}]"#,
        r#"[{"id":"aaaaaaaa11111111","time":5,"tags":["partial"]}]"#,
        r#"[{"id":"aaaaaaaa11111111","time":"t","tags":"partial"}]"#,
        r#"[{"time":"t","tags":["partial"]}]"#,
    ] {
        assert!(plan_of(snapshots, "{}", false).is_err(), "{snapshots}");
    }
    assert!(plan_of("[]", "{}", true).is_err());
}

#[test]
fn a_bad_name_is_refused() {
    for name in ["", "-a", ".a", "a b", "a/b", "a:b"] {
        let host = base_host().with_restic(Box::new(FakeResticRead::default()));
        let answer = plan(&host, Path::new("/r"), Path::new("/p"), name);
        assert!(matches!(answer, Err(Error::Refused(_))), "{name}");
    }
}

/// A folder with a target, a repository and a password file.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "hobnix-brestorect-test-{}-{number}",
            std::process::id()
        ));
        let _removed = fs::remove_dir_all(&dir);
        for folder in ["to/root/var/lib/app", "repo"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("repo/config"), b"x").unwrap();
        fs::write(dir.join("pw"), b"secret").unwrap();
        fs::write(dir.join("to/root/var/lib/app/data"), b"d").unwrap();
        Tmp(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

/// Shares the fake with the host, so the test can read its calls.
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

fn run(
    tmp: &Tmp,
    fake: FakeResticRestorer,
    snapshot: &str,
    root: &str,
    paths: &[&str],
) -> (Result<Vec<String>>, Vec<String>, Vec<String>) {
    let fake = Arc::new(fake);
    let host = base_host().with_restic_restorer(Box::new(Shared(Arc::clone(&fake))));
    let paths: Vec<String> = paths.iter().map(ToString::to_string).collect();
    let mut text = Vec::new();
    let result = apply(
        &host,
        &RestoreCtRequest {
            repository: &tmp.0.join("repo"),
            password_file: &tmp.0.join("pw"),
            snapshot,
            target: &tmp.0.join("to"),
            root,
            paths: &paths,
        },
        &mut |line| text.push(line.to_string()),
    );
    (result, text, fake.calls())
}

#[test]
fn the_restic_call_is_exact_and_missing_paths_are_listed() {
    let tmp = Tmp::new();
    let fake = FakeResticRestorer {
        lines: vec!["restoring".into()],
        ..FakeResticRestorer::default()
    };
    let (result, text, calls) = run(
        &tmp,
        fake,
        ID_A,
        "/root",
        &["/var/lib/app", "/var/lib/gone", "/var/lib/app/data"],
    );
    assert_eq!(result.unwrap(), ["/var/lib/gone"]);
    assert_eq!(text, ["restoring"]);
    assert_eq!(
        calls,
        [format!(
            "restore {ID_A} --target {} --include /root",
            tmp.0.join("to").display()
        )]
    );
}

#[test]
fn a_failing_restic_is_failed_and_a_bad_request_is_refused_before_it() {
    let tmp = Tmp::new();
    let failing = FakeResticRestorer {
        failing: true,
        ..FakeResticRestorer::default()
    };
    let (ended, _, ran) = run(&tmp, failing, ID_A, "/root", &[]);
    assert!(matches!(ended, Err(Error::Failed(_))));
    assert_eq!(ran.len(), 1);
    for (snapshot, root, paths) in [
        ("latest", "/root", vec![]),
        ("XYZ", "/root", vec![]),
        (ID_A, "root", vec![]),
        (ID_A, "/root", vec!["rel"]),
    ] {
        let (refused, _, untouched) =
            run(&tmp, FakeResticRestorer::default(), snapshot, root, &paths);
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "{snapshot} {root}"
        );
        assert!(untouched.is_empty());
    }
    fs::remove_file(tmp.0.join("pw")).unwrap();
    let (no_pw, _, no_calls) = run(&tmp, FakeResticRestorer::default(), ID_A, "/root", &[]);
    assert!(matches!(no_pw, Err(Error::Refused(_))));
    assert!(no_calls.is_empty());
}
