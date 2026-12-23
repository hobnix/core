//! `git` in the cached clone of a repository, for the read path: no prompt, no replace refs and no lazy fetch (a read never reaches the network).

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{self, Call, Stderr, Stdin, Streams};
use crate::system::program::Program;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::Duration;

/// How `git` is started.
#[derive(Debug)]
pub(super) struct GitRunner {
    pub(super) program: Option<Program>,
    pub(super) search_path: OsString,
    pub(super) home: Option<OsString>,
    pub(super) time_limit: Duration,
}

/// What `git` printed.
pub(super) struct Printed {
    pub(super) stdout: Vec<u8>,
    /// More was written than `output_limit` keeps.
    pub(super) is_cut: bool,
}

impl GitRunner {
    /// `git -C <clone> <args>`; None when it did not end with 0.
    pub(super) fn run(
        &self,
        clone: &Path,
        args: &[&str],
        output_limit: usize,
    ) -> Result<Option<Printed>, SystemError> {
        let Some(program) = &self.program else {
            return Err(SystemError::new(
                SystemName::Packages,
                "read",
                "git".to_string(),
                SystemErrorKind::NotFound,
            ));
        };
        let mut environment: Vec<(&str, &OsStr)> = vec![
            ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
            ("GIT_ASKPASS", OsStr::new("true")),
            ("GIT_NO_REPLACE_OBJECTS", OsStr::new("1")),
            ("GIT_NO_LAZY_FETCH", OsStr::new("1")),
        ];
        if let Some(home) = &self.home {
            environment.push(("HOME", home));
        }
        let folder = clone.to_string_lossy();
        let mut all = vec!["-C", folder.as_ref()];
        all.extend_from_slice(args);
        let finished = process::run(
            &Call {
                program,
                args: &all,
                search_path: &self.search_path,
                env: &environment,
                streams: Streams::Unkept {
                    stdin: Stdin::Closed,
                    stderr: Stderr::Dropped,
                },
                time_limit: Some(self.time_limit),
                output_limit,
                run_as: None,
            },
            SystemName::Packages,
            "git",
            &clone.display().to_string(),
        )?;
        Ok((finished.code == Some(0)).then_some(Printed {
            stdout: finished.stdout,
            is_cut: finished.is_stdout_cut,
        }))
    }
}
