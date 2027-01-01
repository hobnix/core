//! An index or its signature, from an https address with `curl` or from a local path, into a file.

use super::super::{CatalogFiles, Verdict, failure};
use super::write_failure;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{self, Call, Streams};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// An index is at most this large.
const INDEX_LIMIT: u64 = 20 << 20;
const TIME_LIMIT: Duration = Duration::from_secs(45);
const OUTPUT_LIMIT: usize = 1 << 16;

/// Writes what `source` holds to `into`.
pub(super) fn load(
    files: &CatalogFiles,
    source: &str,
    into: &Path,
) -> Result<Verdict<()>, SystemError> {
    let refused = |reason: String| Ok(Verdict::Refused(reason));
    if source.starts_with("https://") {
        if let Verdict::Refused(reason) = over_https(files, source, into)? {
            return refused(reason);
        }
    } else {
        let path = source.strip_prefix("file://").unwrap_or(source);
        let mut data = Vec::new();
        let read =
            File::open(path).and_then(|file| file.take(INDEX_LIMIT + 1).read_to_end(&mut data));
        if let Err(error) = read {
            return refused(format!("could not read {source}: {error}"));
        }
        fs::write(into, data).map_err(|error| write_failure(into, error))?;
    }
    let size = fs::metadata(into)
        .map_err(|error| write_failure(into, error))?
        .len();
    if size > INDEX_LIMIT {
        return refused(format!("{source} is larger than {} MB", INDEX_LIMIT >> 20));
    }
    Ok(Verdict::Accepted(()))
}

fn over_https(
    files: &CatalogFiles,
    address: &str,
    into: &Path,
) -> Result<Verdict<()>, SystemError> {
    let Some(program) = &files.curl else {
        return Err(failure(SystemErrorKind::NotFound, "curl"));
    };
    let limit = INDEX_LIMIT.to_string();
    let file = into.display().to_string();
    // a redirect stays on https
    let args = [
        "-sS",
        "--fail",
        "-L",
        "--proto",
        "=https",
        "--max-time",
        "30",
        "--max-filesize",
        &limit,
        "-A",
        "hs-pkg",
        "-o",
        &file,
        "--",
        address,
    ];
    let environment: Vec<(&str, &OsStr)> = files
        .network_environment
        .iter()
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();
    let finished = process::run(
        &Call {
            program,
            args: &args,
            search_path: &files.search_path,
            env: &environment,
            streams: Streams::KeptErrors,
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        },
        SystemName::Packages,
        "curl",
        address,
    )?;
    if finished.code == Some(0) {
        return Ok(Verdict::Accepted(()));
    }
    let said = String::from_utf8_lossy(&finished.stderr);
    let last = said
        .trim()
        .lines()
        .last()
        .unwrap_or("curl failed")
        .to_string();
    Ok(Verdict::Refused(format!(
        "could not fetch {address}: {last}"
    )))
}
