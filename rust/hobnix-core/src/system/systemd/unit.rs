//! The transient unit of a core job (ADR 0038 JR2, JR3): its name and what `systemd-run` is asked to run.

use crate::locks::InstanceName;
use crate::{Error, Result, Secret, jobs};
use std::fmt;

const PREFIX: &str = "hs-job-";
/// The unit systemd starts when a job's unit fails (ADR 0038 JR23): the one shell jobs name (configuration.nix, lib/job.sh). It
/// pushes "<host>: <unit> failed" through notify.sh, outside this program.
const FAILURE_PUSH: &str = "hs-notify-failure@";
/// systemd takes unit names of up to 255 bytes, `.service` included; the failure push `hs-notify-failure@<name>.service` too.
const NAME_LIMIT: usize = 255 - ".service".len() - FAILURE_PUSH.len();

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

    /// The service of an extension package, `hs-ext-svc@<name>.service`. An instance name keeps the same rules as a package name.
    pub fn for_package_service(name: &InstanceName) -> UnitName {
        UnitName(format!("hs-ext-svc@{name}.service"))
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

/// The longest name of a credential.
const CREDENTIAL_NAME_LIMIT: usize = 32;

/// Whether `name` can name a credential: lower-case letters, digits and `-`, 1 to 32 characters. Such a name is safe in a file name
/// and in `LoadCredential=<name>:<path>`.
pub(crate) fn is_credential_name(name: &str) -> bool {
    (1..=CREDENTIAL_NAME_LIMIT).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A password the unit gets through `LoadCredential=` (ADR 0038 JR16), under `name`. Its `Debug` shows the name only.
#[derive(Clone, Copy)]
pub struct UnitCredential<'a> {
    /// The name the unit finds it under in `$CREDENTIALS_DIRECTORY`.
    pub name: &'a str,
    /// The password.
    pub secret: &'a Secret,
}

impl fmt::Debug for UnitCredential<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnitCredential")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What systemd is asked to run. Its arguments are never a secret; a password goes in `credentials`, which reach systemd as the
/// path of a file.
#[derive(Debug, Clone, Copy)]
pub struct JobUnit<'a> {
    name: &'a UnitName,
    description: &'a str,
    args: &'a [&'a str],
    credentials: &'a [UnitCredential<'a>],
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
            credentials: &[],
        })
    }

    /// The same unit, which gets these passwords.
    ///
    /// # Errors
    /// `Refused` for a name that cannot name a credential or comes twice; the name is not repeated.
    pub fn with_credentials(self, credentials: &'a [UnitCredential<'a>]) -> Result<JobUnit<'a>> {
        for (index, credential) in credentials.iter().enumerate() {
            let twice = credentials
                .iter()
                .take(index)
                .any(|earlier| earlier.name == credential.name);
            if twice || !is_credential_name(credential.name) {
                return Err(Error::refused("bad credential name"));
            }
        }
        Ok(JobUnit {
            credentials,
            ..self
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

    /// The passwords the unit gets.
    pub fn credentials(&self) -> &'a [UnitCredential<'a>] {
        self.credentials
    }
}

/// The file a password of `unit` is staged in, in the folder `folder`: `<folder>/<unit>.<credential>`.
pub(super) fn staged_path(folder: &str, unit: &UnitName, credential: &str) -> String {
    format!("{folder}/{}.{credential}", unit.as_str())
}

/// The arguments of `systemd-run` after those of its setting: the unit, `LoadCredential=` for each of `staged` (a name and the path
/// of its file, never a value), `environment` for the unit (names that are never a secret, each with its value), then `hobnix` (an
/// absolute path) with the arguments of the unit.
///
/// A unit with credentials is started without `--no-block`: systemd copies the files when the unit starts, and the staged files are
/// removed once `systemd-run` returns, which is then after the start (the root test tests/root/credential-handover.sh).
pub(super) fn systemd_run_arguments(
    unit: &JobUnit<'_>,
    staged: &[(&str, String)],
    hobnix: &str,
    environment: &[(&str, String)],
) -> Vec<String> {
    let name = unit.name.as_str();
    let mut words = vec![
        format!("--unit={name}"),
        format!("--description={}", unit.description),
    ];
    if staged.is_empty() {
        words.push("--no-block".to_string());
    }
    words.extend([
        "--collect".to_string(),
        "--property=Type=exec".to_string(),
        // JR23: a failure pushes as a shell job's does; a clean end and a cancel (exit 0, SIGTERM) do not
        format!("--property=OnFailure={FAILURE_PUSH}{name}.service"),
    ]);
    words.extend(
        staged
            .iter()
            .map(|(credential, path)| format!("--property=LoadCredential={credential}:{path}")),
    );
    words.extend([
        format!("--setenv=HS_JOB_ID={}", unit.name.job()),
        format!("--setenv=HS_JOB_UNIT={name}"),
        // a script started from the job is treated as one (lib/ilock.sh, lib/secret.sh)
        "--setenv=HS_CALLER=job".to_string(),
    ]);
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
        let fits = format!("20261203-120000-{}-abcd", "a".repeat(201));
        let longest = UnitName::for_job(&fits).expect("229 bytes fit");
        assert_eq!(longest.as_str().len(), 229);
        let over = format!("20261203-120000-{}-abcd", "a".repeat(202));
        let error = UnitName::for_job(&over).expect_err("230 bytes do not");
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
    }

    #[test]
    fn the_failure_push_names_the_unit() {
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("a job id");
        let unit = JobUnit::new(&name, "test", &[]).expect("a unit");
        let words = systemd_run_arguments(&unit, &[], "/x/hobnix", &[]);
        let pushes: Vec<usize> = words
            .iter()
            .enumerate()
            .filter(|(_, word)| word.starts_with("--property=OnFailure="))
            .map(|(index, _)| index)
            .collect();
        assert_eq!(pushes.len(), 1, "{words:?}");
        let push = pushes.first().copied().expect("one push");
        assert_eq!(
            words.get(push).map(String::as_str),
            Some("--property=OnFailure=hs-notify-failure@hs-job-20261203-120000-test-abcd.service")
        );
        let end = words.iter().position(|word| word == "--").expect("--");
        assert!(push < end, "{words:?}");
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

    #[test]
    fn a_credential_needs_a_plain_name_once() {
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("a job id");
        let unit = JobUnit::new(&name, "test", &[]).expect("a unit");
        let secret = Secret::new("hunter2");
        let credential = |called| UnitCredential {
            name: called,
            secret: &secret,
        };
        let good = [credential("pw"), credential("disk-passphrase")];
        let given = unit.with_credentials(&good).expect("good names");
        assert_eq!(given.credentials().len(), 2);
        for bad in [
            vec![credential("../pw")],
            vec![credential("a:b")],
            vec![credential("pw"), credential("pw")],
        ] {
            let error = unit.with_credentials(&bad).expect_err("refused");
            assert_eq!(error.message(), "bad credential name");
        }
    }

    #[test]
    fn debug_shows_no_value() {
        let secret = Secret::new("hunter2");
        let credential = UnitCredential {
            name: "pw",
            secret: &secret,
        };
        let name = UnitName::for_job("20261203-120000-test-abcd").expect("a job id");
        let credentials = [credential];
        let unit = JobUnit::new(&name, "test", &[])
            .and_then(|unit| unit.with_credentials(&credentials))
            .expect("a unit");
        for text in [format!("{credential:?}"), format!("{unit:?}")] {
            assert!(text.contains("pw") && !text.contains("hunter2"), "{text}");
        }
    }
}
