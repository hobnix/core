//! The start of a background job through lib/job-start.sh (`hs_job`).

use super::contract::JobSpec;
use super::{BashScripts, Run};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{Stderr, Stdin, Streams};

impl BashScripts {
    /// The name of the unit of the started job.
    pub(super) fn started_unit(&self, job: &JobSpec) -> Result<String, SystemError> {
        const ACTION: &str = "start the job";
        let script = self.in_folder("lib/job-start.sh");
        let mut args = vec![job.slug.as_str(), job.description.as_str(), "--"];
        args.extend(job.argv.iter().map(String::as_str));
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &args,
            environment: &self.job_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Terminal,
                stderr: Stderr::Terminal,
            },
            time_limit: Some(self.start_job_time_limit),
        })?;
        let failure = |kind| SystemError::new(SystemName::Scripts, ACTION, job.slug.as_str(), kind);
        if finished.code != Some(0) {
            return Err(failure(SystemErrorKind::Exited(finished.code)));
        }
        if finished.is_stdout_cut {
            return Err(failure(SystemErrorKind::Unparsable));
        }
        Ok(String::from_utf8_lossy(&finished.stdout)
            .trim_end_matches('\n')
            .to_string())
    }
}
