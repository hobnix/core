//! The data `hs backup status` shows about the repository (#1443): how many snapshots it holds and how many bytes it uses. The
//! formatting stays in scripts/backup.sh (terminal output goes through ui.sh); this is what its `jq` calls read.

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use serde_json::Value;
use std::path::Path;

fn unreadable(what: &str) -> Error {
    Error::failed(format!(
        "the answer of restic has an unexpected shape: {what}"
    ))
}

/// The two lines of `hobnix backup-read stats`: `snapshots<TAB>count` and `repo_bytes<TAB>bytes`.
///
/// # Errors
/// Failed when restic is not there, ends with an error, or answers something else than a list of snapshots and a total size.
pub fn repository_lines(
    host: &Host,
    repository: &Path,
    password_file: &Path,
) -> Result<Vec<String>> {
    let restic = host.restic();
    let snapshots: Value =
        serde_json::from_slice(&restic.snapshots(repository, password_file, None)?)
            .map_err(|cause| unreadable("snapshots are not JSON").because(cause))?;
    let Value::Array(items) = snapshots else {
        return Err(unreadable("snapshots are not a list"));
    };
    let stats: Value = serde_json::from_slice(&restic.raw_data_stats(repository, password_file)?)
        .map_err(|cause| unreadable("stats are not JSON").because(cause))?;
    let bytes = stats
        .get("total_size")
        .and_then(Value::as_u64)
        .ok_or_else(|| unreadable("total_size"))?;
    Ok(vec![
        format!("snapshots\t{}", items.len()),
        format!("repo_bytes\t{bytes}"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeKernel, FakeResticRead, FakeScripts, FakeSystemd};

    fn host(restic: FakeResticRead) -> Host {
        Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        )
        .with_restic(Box::new(restic))
    }

    fn lines(snapshots: &str, stats: &str, failing: bool) -> Result<Vec<String>> {
        let host = host(FakeResticRead {
            snapshots: snapshots.into(),
            stats: stats.into(),
            failing,
            ..FakeResticRead::default()
        });
        repository_lines(&host, Path::new("/r"), Path::new("/p"))
    }

    #[test]
    fn the_count_and_the_size_are_two_lines() {
        let answer = lines(
            r#"[{"a":1},{"a":2}]"#,
            r#"{"total_size":91000000000}"#,
            false,
        );
        assert_eq!(answer.unwrap(), ["snapshots\t2", "repo_bytes\t91000000000"]);
        let empty = lines("[]", r#"{"total_size":0}"#, false);
        assert_eq!(empty.unwrap(), ["snapshots\t0", "repo_bytes\t0"]);
    }

    #[test]
    fn an_odd_answer_or_a_failing_restic_is_a_failure() {
        for (snapshots, stats, failing) in [
            ("[]", "{}", false),
            ("[]", r#"{"total_size":-1}"#, false),
            ("[]", r#"{"total_size":1.5}"#, false),
            ("[]", r#"{"total_size":"7"}"#, false),
            ("{}", r#"{"total_size":1}"#, false),
            ("[", r#"{"total_size":1}"#, false),
            ("[]", "", false),
            ("[]", r#"{"total_size":1}"#, true),
        ] {
            assert!(lines(snapshots, stats, failing).is_err(), "{stats}");
        }
    }
}
