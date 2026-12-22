use super::*;
use crate::system::fake::{FakeKernel, FakeResticRead, FakeScripts, FakeSystemd};
use std::path::Path;

fn host(restic: FakeResticRead) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic(Box::new(restic))
}

const SNAPSHOTS: &str = r#"[{"short_id":"1234567a","id":"1234567890abcdef","time":"2026-10-21T04:00:02Z","tags":["shares","partial"]},{"short_id":"abcdef01","id":"abcdef0123456789","time":"2026-10-20T04:00:01.5Z","tags":["shares"]}]"#;

#[test]
fn snapshots_are_sorted_by_time_and_cut_to_the_minute() {
    let host = host(FakeResticRead {
        snapshots: SNAPSHOTS.into(),
        ..FakeResticRead::default()
    });
    let lines = snapshot_lines(&host, Path::new("/r"), Path::new("/p"), "shares").unwrap();
    assert_eq!(
        lines,
        [
            "abcdef01\t2026-10-20 04:00\tshares",
            "1234567a\t2026-10-21 04:00\tshares,partial"
        ]
    );
}

#[test]
fn find_rows_carry_the_time_of_the_snapshot_and_a_default_size() {
    let find = r#"[{"snapshot":"abcdef0123456789","matches":[{"path":"/a\tb","type":"file","size":12}]},{"snapshot":"1234567890abcdef","matches":[{"path":"/d","type":"dir"}]},{"snapshot":"unknown00","matches":[{"path":"/x","type":"file","size":1}]}]"#;
    let host = host(FakeResticRead {
        snapshots: SNAPSHOTS.into(),
        find: find.into(),
        failing: false,
        ..FakeResticRead::default()
    });
    let lines = find_lines(&host, Path::new("/r"), Path::new("/p"), "x").unwrap();
    assert_eq!(
        lines,
        [
            "abcdef01\t2026-10-20 04:00\t/a\\tb\tfile\t12",
            "12345678\t2026-10-21 04:00\t/d\tdir\t0",
            "unknown0\t\t/x\tfile\t1",
        ]
    );
}

#[test]
fn find_prints_at_most_200_rows() {
    let matches = vec![r#"{"path":"/p","type":"file","size":1}"#; 150].join(",");
    let find = format!(
        r#"[{{"snapshot":"abcdef0123456789","matches":[{matches}]}},{{"snapshot":"1234567890abcdef","matches":[{matches}]}}]"#
    );
    let host = host(FakeResticRead {
        snapshots: SNAPSHOTS.into(),
        find: find.into(),
        failing: false,
        ..FakeResticRead::default()
    });
    assert_eq!(
        find_lines(&host, Path::new("/r"), Path::new("/p"), "p")
            .unwrap()
            .len(),
        200
    );
}

#[test]
fn a_failing_restic_or_an_odd_answer_is_a_failure() {
    let failing = host(FakeResticRead {
        failing: true,
        ..FakeResticRead::default()
    });
    assert!(snapshot_lines(&failing, Path::new("/r"), Path::new("/p"), "shares").is_err());
    assert!(find_lines(&failing, Path::new("/r"), Path::new("/p"), "x").is_err());
    for answer in [
        "",
        "{}",
        r#"[{"short_id":"a","time":"t"}]"#,
        r#"[{"short_id":"a","tags":[]}]"#,
    ] {
        let odd = host(FakeResticRead {
            snapshots: answer.into(),
            ..FakeResticRead::default()
        });
        assert!(
            snapshot_lines(&odd, Path::new("/r"), Path::new("/p"), "shares").is_err(),
            "{answer}"
        );
    }
}
