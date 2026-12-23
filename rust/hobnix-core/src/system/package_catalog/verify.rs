//! The signature of an index (`verify_signature` of `scripts/lib/pkg_index.py`): `ssh-keygen -Y find-principals` names who may have signed, then
//! `-Y verify` with the namespace `hobnix-index` checks the signature over the bytes of the file. Nothing in the file is trusted before that.

use super::{CatalogFiles, Verdict, failure};
use crate::Secret;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{self, Call, Finished, Stderr, Stdin, Streams};
use crate::system::program::Program;
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

const NAMESPACE: &str = "hobnix-index";
const TIME_LIMIT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: usize = 1 << 16;

/// One start of `ssh-keygen` with `input` on its standard input.
fn keygen(
    files: &CatalogFiles,
    program: &Program,
    args: &[&str],
    input: &Secret,
    object: &str,
) -> Result<Finished, SystemError> {
    process::run(
        &Call {
            program,
            args,
            search_path: &files.search_path,
            env: &[("LC_ALL", OsStr::new("C"))],
            streams: Streams::Unkept {
                stdin: Stdin::Secret(input),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        },
        SystemName::Packages,
        "ssh-keygen",
        object,
    )
}

/// Checks the signature file beside `index` against the signers. The bytes of the index are given on standard input, which this
/// runner keeps for what is given to a program; they are no secret.
pub(super) fn signature(
    files: &CatalogFiles,
    index: &Path,
    text: &str,
    signers: &Path,
) -> Result<Verdict<()>, SystemError> {
    let mut sig = index.as_os_str().to_os_string();
    sig.push(".sig");
    if !Path::new(&sig).is_file() {
        return Ok(Verdict::Refused(
            "no signature file (index.json.sig)".to_string(),
        ));
    }
    let Some(program) = &files.ssh_keygen else {
        return Err(failure(SystemErrorKind::NotFound, "ssh-keygen"));
    };
    let (sig, signers) = (sig.to_string_lossy(), signers.to_string_lossy());
    let object = index.display().to_string();
    let found = keygen(
        files,
        program,
        &["-Y", "find-principals", "-f", &signers, "-s", &sig],
        &Secret::new(""),
        &object,
    )?;
    let who: Vec<String> = String::from_utf8_lossy(&found.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if found.code != Some(0) || who.is_empty() {
        return Ok(Verdict::Refused(
            "the signer is not in the trusted keys".to_string(),
        ));
    }
    let data = Secret::new(text);
    for principal in &who {
        let args = [
            "-Y", "verify", "-f", &signers, "-I", principal, "-n", NAMESPACE, "-s", &sig,
        ];
        if keygen(files, program, &args, &data, &object)?.code == Some(0) {
            return Ok(Verdict::Accepted(()));
        }
    }
    Ok(Verdict::Refused(
        "the signature does not match the index".to_string(),
    ))
}
