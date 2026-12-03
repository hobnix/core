//! The transient unit of a core job (ADR 0038 JR2, JR3): its name and what `systemd-run` is asked to run.

use crate::{Error, Result, jobs};

const PREFIX: &str = "hs-job-";
/// systemd takes unit names of up to 255 bytes, `.service` included.
const NAME_LIMIT: usize = 255 - ".service".len();

/// A unit name `hs-job-<job id>` (JR3); built only from a valid job id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitName(String);

impl UnitName {
    /// The unit of the job `id`.
    ///
    /// # Errors
    /// `Refused` when `id` is no job id or makes a name longer than systemd takes. The id is not repeated: it came from outside.
    pub fn for_job(id: &str) -> Result<UnitName> {
        let name = format!("{PREFIX}{id}");
        if !jobs::valid_id(id) || name.len() > NAME_LIMIT {
            return Err(Error::refused("not a job id: no unit is named after it"));
        }
        Ok(UnitName(name))
    }

    /// The name as systemd knows it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id of the job the unit is named after.
    pub fn job(&self) -> &str {
        self.0.strip_prefix(PREFIX).unwrap_or_default()
    }
}

/// What systemd is asked to run. Never a secret: step 6 adds the credentials.
#[derive(Debug, Clone, Copy)]
pub struct JobUnit<'a> {
    name: &'a UnitName,
    description: &'a str,
    args: &'a [&'a str],
}

impl<'a> JobUnit<'a> {
    /// The unit `name`, shown as `description`, that runs this program with `args` (`["job", "run", <id>]`).
    ///
    /// # Errors
    /// `Refused` for a description that is not one line: a control character in it.
    pub fn new(
        name: &'a UnitName,
        description: &'a str,
        args: &'a [&'a str],
    ) -> Result<JobUnit<'a>> {
        if description.chars().any(char::is_control) {
            return Err(Error::refused("bad unit description"));
        }
        Ok(JobUnit {
            name,
            description,
            args,
        })
    }

    /// The name of the unit.
    pub fn name(&self) -> &'a UnitName {
        self.name
    }

    /// The arguments of this program in the unit.
    pub fn args(&self) -> &'a [&'a str] {
        self.args
    }
}

/// The arguments of `systemd-run` after those of its setting: the unit, `environment` for it (names that are never a secret, each
/// with its value), then `hobnix` (an absolute path) with the arguments of the unit.
pub(super) fn systemd_run_arguments(
    unit: &JobUnit<'_>,
    hobnix: &str,
    environment: &[(&str, String)],
) -> Vec<String> {
    let name = unit.name.as_str();
    let mut words = vec![
        format!("--unit={name}"),
        format!("--description={}", unit.description),
        "--no-block".to_string(),
        "--collect".to_string(),
        "--property=Type=exec".to_string(),
        format!("--setenv=HS_JOB_ID={}", unit.name.job()),
        format!("--setenv=HS_JOB_UNIT={name}"),
        // a script started from the job is treated as one (lib/ilock.sh, lib/secret.sh)
        "--setenv=HS_CALLER=job".to_string(),
    ];
    words.extend(
        environment
            .iter()
            .map(|(variable, value)| format!("--setenv={variable}={value}")),
    );
    words.extend(["--".to_string(), hobnix.to_string()]);
    words.extend(unit.args.iter().map(|arg| (*arg).to_string()));
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_names_come_from_job_ids() {
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("a job id");
        assert_eq!(name.as_str(), "hs-job-20261203-120000-test-abcd");
        assert_eq!(name.job(), "20261203-120000-test-abcd");
        let long = format!("20261203-120000-{}-abcd", "a".repeat(1 << 20));
        for bad in ["", "../x", "a b", "20261203-120000-a b-abcd", long.as_str()] {
            let error = UnitName::for_job(bad).expect_err("no job id");
            assert!(matches!(error, Error::Refused(_)), "{error:?}");
            assert!(!error.message().contains("../x"));
        }
    }

    #[test]
    fn a_description_with_a_newline_is_refused() {
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("a job id");
        for bad in ["two\nlines", "a\rb", "tab\there", "nul\0"] {
            let error = JobUnit::new(&name, bad, &[]).expect_err("not one line");
            assert_eq!(error.message(), "bad unit description");
        }
        assert!(JobUnit::new(&name, "Start the instance web (ü)", &[]).is_ok());
    }
}
