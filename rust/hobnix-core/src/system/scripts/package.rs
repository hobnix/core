//! What a package install or update still asks Python (issue #1847): the checks of the staged copy (`pkg.py stage-check`), which stay the one
//! place of those rules, and which services use the package (`lib/pkg_restart.py`).

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::process::{Finished, Streams};
use super::run::Run;
use super::{BashScripts, StageAnswer, StageCheck, UpdateFacts};
use std::time::Duration;

/// The checks read the whole copy and run the row checks of the registry.
const CHECK_TIME_LIMIT: Duration = Duration::from_mins(10);
/// Reading the manifests of the installed packages takes a moment.
const RESTART_TIME_LIMIT: Duration = Duration::from_secs(30);
const CHECK: &str = "check the staged package";
const FACTS: &str = "read what an update would bring";
const CHANGES: &str = "read the changes of an update";
const RESTART: &str = "find the services of the package";

impl BashScripts {
    pub(super) fn run_stage_check(
        &self,
        check: &StageCheck<'_>,
    ) -> Result<StageAnswer, SystemError> {
        let script = self.in_folder("pkg.py");
        let mut args = vec![
            "stage-check",
            check.name,
            check.folder,
            "--repo",
            check.repository,
            "--tag",
            check.tag,
        ];
        if let Some(accepted) = check.accepted {
            args.extend(["--accept", accepted]);
        }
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

    pub(super) fn run_update_facts(&self, name: &str) -> Result<UpdateFacts, SystemError> {
        let script = self.in_folder("pkg.py");
        let args = ["update", name, "--facts"];
        let finished =
            self.run_package_python(FACTS, script.as_deref(), &args, CHECK_TIME_LIMIT)?;
        let failure = |code| {
            SystemError::new(
                SystemName::Scripts,
                FACTS,
                name,
                SystemErrorKind::Exited(code),
            )
        };
        match finished.code {
            Some(0) => {
                facts_of(&String::from_utf8_lossy(&finished.stdout)).ok_or_else(|| failure(Some(0)))
            }
            Some(1) => match refusal_of(&String::from_utf8_lossy(&finished.stderr)) {
                StageAnswer::Refused { reason, code } => Ok(UpdateFacts::Refused { reason, code }),
                StageAnswer::Passed => Err(failure(Some(1))),
            },
            code => Err(failure(code)),
        }
    }

    pub(super) fn run_update_changes(
        &self,
        name: &str,
        tag: &str,
        seen: &str,
    ) -> Result<String, SystemError> {
        let script = self.in_folder("pkg.py");
        // without --yes and without a terminal the script prints the changes and then refuses, which is exit code 1
        let args = ["update", name, "--tag", tag, "--seen", seen];
        let finished =
            self.run_package_python(CHANGES, script.as_deref(), &args, CHECK_TIME_LIMIT)?;
        let mut text = String::from_utf8_lossy(&finished.stdout).into_owned();
        if finished.code != Some(1) || text.trim().is_empty() {
            return Err(SystemError::new(
                SystemName::Scripts,
                CHANGES,
                name,
                SystemErrorKind::Exited(finished.code),
            ));
        }
        if finished.is_stdout_cut {
            text.push_str("\nThe changes are too long to be shown in full.\n");
        }
        Ok(text)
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

    pub(super) fn run_migrate_repositories(&self) -> Result<(), SystemError> {
        const MIGRATE: &str = "migrate";
        let script = self.in_folder("pkg.py");
        let args = ["repo", "migrate"];
        let finished =
            self.run_package_python(MIGRATE, script.as_deref(), &args, CHECK_TIME_LIMIT)?;
        if finished.code != Some(0) {
            return Err(SystemError::new(
                SystemName::Scripts,
                MIGRATE,
                "the installed packages",
                SystemErrorKind::Exited(finished.code),
            ));
        }
        Ok(())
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

/// `current`, or `tag`, `seen` and one `perm` line per new permission; None for anything else.
fn facts_of(lines: &str) -> Option<UpdateFacts> {
    let (mut tag, mut seen, mut permissions) = (None, None, Vec::new());
    for line in lines.lines() {
        match line.split_once('\t') {
            None if line == "current" => return Some(UpdateFacts::Current),
            Some(("tag", value)) => tag = Some(value.to_string()),
            Some(("seen", value)) => seen = Some(value.to_string()),
            Some(("perm", value)) => permissions.push(value.to_string()),
            _ => return None,
        }
    }
    Some(UpdateFacts::Newer {
        tag: tag?,
        seen: seen?,
        permissions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_of_an_update_are_read_and_anything_else_is_not() {
        assert_eq!(facts_of("current\n"), Some(UpdateFacts::Current));
        assert_eq!(
            facts_of("tag\tv2\nseen\tabc\nperm\tnetwork\n"),
            Some(UpdateFacts::Newer {
                tag: "v2".to_string(),
                seen: "abc".to_string(),
                permissions: vec!["network".to_string()],
            })
        );
        assert_eq!(facts_of("tag\tv2\n"), None);
        assert_eq!(facts_of("something\n"), None);
    }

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
