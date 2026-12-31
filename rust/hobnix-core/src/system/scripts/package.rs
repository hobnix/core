//! What a package install still asks Python (issue #1847): the checks of the staged copy (`pkg.py stage-check`), which stay the one
//! place of those rules, and which services use the package (`lib/pkg_restart.py`).

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::process::{Finished, Streams};
use super::run::Run;
use super::{BashScripts, StageAnswer, StageCheck};
use std::time::Duration;

/// The checks read the whole copy and run the row checks of the registry.
const CHECK_TIME_LIMIT: Duration = Duration::from_mins(10);
/// Reading the manifests of the installed packages takes a moment.
const RESTART_TIME_LIMIT: Duration = Duration::from_secs(30);
const CHECK: &str = "check the staged package";
const RESTART: &str = "find the services of the package";

impl BashScripts {
    pub(super) fn run_stage_check(
        &self,
        check: &StageCheck<'_>,
    ) -> Result<StageAnswer, SystemError> {
        let script = self.in_folder("pkg.py");
        let args = [
            "stage-check",
            check.name,
            check.folder,
            "--repo",
            check.repository,
            "--tag",
            check.tag,
        ];
        let finished =
            self.run_package_python(CHECK, script.as_deref(), &args, CHECK_TIME_LIMIT)?;
        match finished.code {
            Some(0) => Ok(StageAnswer::Passed),
            Some(1) => Ok(refusal_of(&String::from_utf8_lossy(&finished.stderr))),
            code => Err(SystemError::new(
                SystemName::Scripts,
                CHECK,
                check.name,
                SystemErrorKind::Exited(code),
            )),
        }
    }

    pub(super) fn run_package_services(
        &self,
        current: &str,
        name: &str,
    ) -> Result<Vec<String>, SystemError> {
        let script = self.in_folder("lib/pkg_restart.py");
        let args = [current, name, "--providers"];
        let finished =
            self.run_package_python(RESTART, script.as_deref(), &args, RESTART_TIME_LIMIT)?;
        if finished.code != Some(0) {
            return Err(SystemError::new(
                SystemName::Scripts,
                RESTART,
                name,
                SystemErrorKind::Exited(finished.code),
            ));
        }
        Ok(String::from_utf8_lossy(&finished.stdout)
            .lines()
            .map(str::to_string)
            .collect())
    }

    fn run_package_python(
        &self,
        action: &'static str,
        script: Option<&str>,
        args: &[&str],
        time_limit: Duration,
    ) -> Result<Finished, SystemError> {
        self.run_with(
            self.python.as_ref(),
            "python3",
            Run {
                action,
                script,
                args,
                environment: &self.package_environment,
                streams: Streams::KeptErrors,
                time_limit: Some(time_limit),
            },
        )
    }
}

/// pkg.py writes the reason and then `code<TAB><code>` when the refusal has one.
fn refusal_of(errors: &str) -> StageAnswer {
    let mut code = None;
    let mut reason = Vec::new();
    for line in errors.lines() {
        match line.strip_prefix("code\t") {
            Some(named) => code = Some(named.to_string()),
            None => reason.push(line),
        }
    }
    StageAnswer::Refused {
        reason: reason.join("\n"),
        code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_line_is_not_part_of_the_reason() {
        assert_eq!(
            refusal_of("files: the core is too old\ncode\tpkg.core-too-old\n"),
            StageAnswer::Refused {
                reason: "files: the core is too old".to_string(),
                code: Some("pkg.core-too-old".to_string()),
            }
        );
    }
}
