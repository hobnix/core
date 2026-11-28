//! hs sys secrets plan|start: the vault and the secrets (the rows scripts/vault-change.sh answered). No output, no argv.

use crate::{Error, Result};
use std::process::{Command, Stdio};

/// Runs the job library, then `hs_job <slug> <description> -- <argv...>`; prints the unit name.
const JOB_WRAPPER: &str = r#"set -uo pipefail; . "$1" || exit 1; shift; hs_job "$@""#;

/// The name of a secret: `^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretName(String);

impl SecretName {
    /// `s` as the name of a secret, None when it has another form. A name that passes is no path and no option.
    pub fn parse(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        let first_ok = bytes.first().is_some_and(u8::is_ascii_alphanumeric);
        let rest_ok = bytes
            .iter()
            .skip(1)
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if (1..=61).contains(&bytes.len()) && first_ok && rest_ok {
            Some(SecretName(s.to_string()))
        } else {
            None
        }
    }

    /// The name itself.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the vault page can ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Save a copy of the LUKS header of the vault.
    HeaderBackup,
    /// Move these secrets into the vault; with no names, the usual ones that exist.
    Move(Vec<SecretName>),
    /// Close the vault. It has to be confirmed.
    Close,
    /// Make the files that hold secrets readable by root only.
    SecretsFix,
}

impl Action {
    /// The action named by a word; `Move` comes with no names.
    pub fn parse(word: &str) -> Option<Action> {
        match word {
            "header-backup" => Some(Action::HeaderBackup),
            "move" => Some(Action::Move(Vec::new())),
            "close" => Some(Action::Close),
            "secrets-fix" => Some(Action::SecretsFix),
            _ => None,
        }
    }

    /// The word that names the action, as [`Action::parse`] reads it.
    pub fn word(&self) -> &'static str {
        match self {
            Action::HeaderBackup => "header-backup",
            Action::Move(_) => "move",
            Action::Close => "close",
            Action::SecretsFix => "secrets-fix",
        }
    }
}

/// State of the vault as `vault.sh usage` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    /// Unlocked: its content can be used.
    Open,
    /// There is a vault, and it is locked.
    Closed,
    /// No vault, or no answer that says it is open or closed.
    Absent,
}

impl VaultState {
    /// Reads the first `state<TAB>value` line of the usage output.
    pub fn from_usage(stdout: &str) -> VaultState {
        let line = stdout
            .split('\n')
            .find(|l| l.split('\t').next() == Some("state"));
        match line.and_then(|l| l.split('\t').nth(1)).unwrap_or("") {
            "open" => VaultState::Open,
            "closed" => VaultState::Closed,
            _ => VaultState::Absent,
        }
    }
}

/// Where the scripts are (`HS_SCRIPTS`, as `hs` exports it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The vault script (`vault.sh`).
    pub vault: String,
    /// The script that looks after the files with secrets (`secrets.sh`).
    pub secrets: String,
    /// The shell library that starts background jobs (`lib/job.sh`).
    pub job_lib: String,
}

impl Paths {
    /// The paths under `HS_SCRIPTS`; `HS_VAULT` and `HS_SECRETS` name another vault or secrets script.
    ///
    /// # Errors
    /// `Missing` when `HS_SCRIPTS` is not set or empty, also when the other two are set.
    pub fn from_env() -> Result<Paths> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let scripts = var("HS_SCRIPTS")
            .ok_or_else(|| Error::missing("HS_SCRIPTS is not set (run it through hs)"))?;
        Ok(Paths {
            vault: var("HS_VAULT").unwrap_or_else(|| format!("{scripts}/vault.sh")),
            secrets: var("HS_SECRETS").unwrap_or_else(|| format!("{scripts}/secrets.sh")),
            job_lib: format!("{scripts}/lib/job.sh"),
        })
    }
}

/// A background job: what `hs_job` gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSpec {
    /// The short name that the unit and the record are named after.
    pub slug: String,
    /// What the job does, as the job list shows it.
    pub description: String,
    /// The command to run, program first. Names only: no secret goes into an argument.
    pub argv: Vec<String>,
}

/// What the page shows before the user confirms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// What will happen, in a few words.
    pub heading: &'static str,
    /// What is done, in order.
    pub steps: Vec<String>,
    /// Warnings to show before the person agrees.
    pub dangers: Vec<&'static str>,
    /// Advice that is no warning.
    pub note: Option<&'static str>,
    /// The `hs` command that does the same in a terminal.
    pub command: String,
    /// The word the person has to type to agree; None when none is needed.
    pub confirm_name: Option<&'static str>,
    /// True when the page has to expect the work to take long.
    pub long: bool,
    /// What [`start`] runs.
    pub job: JobSpec,
}

/// The outside world: the vault script and the job runner.
pub trait Host {
    /// stdout of `bash <vault> usage` (stdin /dev/null, stderr dropped); "" when it cannot run
    fn vault_usage(&self, vault: &str) -> String;
    /// starts the job through `hs_job` of `job_lib`, returns the unit name
    ///
    /// # Errors
    /// `Failed` when the job cannot be started.
    fn start_job(&self, job_lib: &str, job: &JobSpec) -> Result<String>;
}

/// The real host: child processes.
#[derive(Debug)]
pub struct SystemHost {
    caller: String,
}

impl SystemHost {
    /// The real host. The scripts it runs learn who calls them from `HS_CALLER`, `ui` when that is not set or empty.
    pub fn from_env() -> SystemHost {
        let caller = std::env::var("HS_CALLER")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "ui".to_string());
        SystemHost { caller }
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env("HS_PLAIN", "1")
            .env("HS_LANG", "en")
            .env("HS_CALLER", &self.caller)
            .env_remove("HS_GUIDED_TTY");
        c
    }
}

impl Host for SystemHost {
    fn vault_usage(&self, vault: &str) -> String {
        match self
            .command("bash")
            .arg(vault)
            .arg("usage")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
            Err(_) => String::new(),
        }
    }

    fn start_job(&self, job_lib: &str, job: &JobSpec) -> Result<String> {
        let failed = || Error::failed("the job could not be started");
        let o = self
            .command("bash")
            .arg("-c")
            .arg(JOB_WRAPPER)
            .arg("hobnix-job")
            .arg(job_lib)
            .arg(&job.slug)
            .arg(&job.description)
            .arg("--")
            .args(&job.argv)
            .stdin(Stdio::inherit())
            .stderr(Stdio::inherit())
            .stdout(Stdio::piped())
            .output()
            .map_err(|_| failed())?;
        if !o.status.success() {
            return Err(failed());
        }
        Ok(String::from_utf8_lossy(&o.stdout)
            .trim_end_matches('\n')
            .to_string())
    }
}

fn job(slug: &str, description: &str, argv: Vec<String>) -> JobSpec {
    JobSpec {
        slug: slug.to_string(),
        description: description.to_string(),
        argv,
    }
}

/// Every action but `secrets-fix` needs an open vault.
fn require_open_vault(action: &Action, paths: &Paths, host: &dyn Host) -> Result<()> {
    if matches!(action, Action::SecretsFix) {
        return Ok(());
    }
    let refusal = match VaultState::from_usage(&host.vault_usage(&paths.vault)) {
        VaultState::Open => return Ok(()),
        VaultState::Closed if matches!(action, Action::Close) => "The vault is closed already.",
        VaultState::Closed => {
            "The vault is closed: unlock it first (the unlock page, or hs unlock)."
        }
        VaultState::Absent => "There is no vault on this server (hs vault init).",
    };
    Err(Error::refused(refusal))
}

fn header_backup_plan(vault: &str) -> Plan {
    Plan {
        heading: "save the LUKS header of the vault",
        steps: vec![
            "write the header to /var/lib/hs/vault-header (mode 600, part of the host backup)"
                .into(),
        ],
        dangers: vec![],
        note: Some(
            "Keep a copy elsewhere too: with the header and the passphrase the vault opens even when the partition is damaged.",
        ),
        command: "hs vault header-backup".into(),
        confirm_name: None,
        long: false,
        job: job(
            "vault-header-backup",
            "hs vault header-backup",
            vec!["bash".into(), vault.to_string(), "header-backup".into()],
        ),
    }
}

/// No names means the usual secrets.
fn move_plan(vault: &str, names: &[SecretName]) -> Plan {
    let joined = names
        .iter()
        .map(SecretName::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let what = if names.is_empty() {
        "the usual secrets that exist"
    } else {
        joined.as_str()
    };
    let mut argv: Vec<String> = vec!["bash".into(), vault.to_string(), "move".into()];
    argv.extend(names.iter().map(|name| name.as_str().to_string()));
    Plan {
        heading: "move secrets into the vault",
        steps: vec![format!(
            "copy {what} into the vault, check the copy, overwrite the old file and leave a link at the old path"
        )],
        dangers: vec![],
        note: Some("Safe to run again: what is in the vault already is skipped."),
        command: format!("hs vault move {joined}"),
        confirm_name: None,
        long: false,
        job: job("vault-move", "hs vault move", argv),
    }
}

fn close_plan(vault: &str) -> Plan {
    Plan {
        heading: "close the vault",
        steps: vec!["close the vault; it is refused while something uses it".into()],
        dangers: vec![
            "Everything that needs a secret (the backup password, the router key, the domain database) waits until the unlock.",
        ],
        note: None,
        command: "hs vault close --yes".into(),
        confirm_name: Some("close"),
        long: false,
        job: job(
            "vault-close",
            "hs vault close",
            vec![
                "bash".into(),
                vault.to_string(),
                "close".into(),
                "--yes".into(),
            ],
        ),
    }
}

fn secrets_fix_plan(secrets: &str) -> Plan {
    Plan {
        heading: "set root-only permissions on the secrets",
        steps: vec![
            "make the files that hold secrets readable by root only (the content of the vault is not touched)"
                .into(),
        ],
        dangers: vec![],
        note: None,
        command: "hs secrets fix".into(),
        confirm_name: None,
        long: false,
        job: job(
            "vault-secrets-fix",
            "hs vault secrets-fix",
            vec!["bash".into(), secrets.to_string(), "fix".into()],
        ),
    }
}

/// What the action would do. Changes nothing.
///
/// # Errors
/// `Refused` when the vault is not in the state the action needs: every action but `secrets-fix` needs an open one. A vault whose
/// state cannot be asked counts as absent.
pub fn plan(action: &Action, paths: &Paths, host: &dyn Host) -> Result<Plan> {
    require_open_vault(action, paths, host)?;
    Ok(match action {
        Action::HeaderBackup => header_backup_plan(&paths.vault),
        Action::Move(names) => move_plan(&paths.vault, names),
        Action::Close => close_plan(&paths.vault),
        Action::SecretsFix => secrets_fix_plan(&paths.secrets),
    })
}

/// Starts the job of the action; returns the unit name. `close` needs the typed word.
///
/// # Errors
/// Those of [`plan`]; `Refused` when `close` comes without the confirmation word `close`; what [`Host::start_job`] returns when the job
/// cannot be started.
pub fn start(
    action: &Action,
    confirm: Option<&str>,
    paths: &Paths,
    host: &dyn Host,
) -> Result<String> {
    let p = plan(action, paths, host)?;
    if matches!(action, Action::Close) && confirm != Some("close") {
        return Err(Error::refused("type the word to confirm: close"));
    }
    host.start_job(&paths.job_lib, &p.job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeHost {
        usage: String,
        is_job_failing: bool,
        calls: RefCell<Vec<String>>,
        jobs: RefCell<Vec<JobSpec>>,
    }

    impl FakeHost {
        fn new(state: &str) -> FakeHost {
            FakeHost {
                usage: if state.is_empty() {
                    String::new()
                } else {
                    format!("state\t{state}\n")
                },
                is_job_failing: false,
                calls: RefCell::new(Vec::new()),
                jobs: RefCell::new(Vec::new()),
            }
        }
    }

    impl Host for FakeHost {
        fn vault_usage(&self, vault: &str) -> String {
            self.calls.borrow_mut().push(vault.to_string());
            self.usage.clone()
        }
        fn start_job(&self, _job_lib: &str, job: &JobSpec) -> Result<String> {
            self.jobs.borrow_mut().push(job.clone());
            if self.is_job_failing {
                Err(Error::failed("the job could not be started"))
            } else {
                Ok("hs-job-1".into())
            }
        }
    }

    fn assert_refused(error: &Error, text: &str) {
        assert!(
            matches!(error, Error::Refused(reason) if reason.message() == text),
            "{error:?}"
        );
    }

    fn paths() -> Paths {
        Paths {
            vault: "/s/vault.sh".into(),
            secrets: "/s/secrets.sh".into(),
            job_lib: "/s/lib/job.sh".into(),
        }
    }

    fn name(s: &str) -> SecretName {
        SecretName::parse(s).unwrap()
    }

    #[test]
    fn names() {
        assert!(SecretName::parse("restic-password").is_some());
        assert!(SecretName::parse(&"a".repeat(61)).is_some());
        for bad in ["a b", "", "-x", ".x", "ä"] {
            assert!(SecretName::parse(bad).is_none(), "{bad}");
        }
        assert!(SecretName::parse(&"a".repeat(62)).is_none());
        assert_eq!(name("a.b").as_str(), "a.b");
    }

    #[test]
    fn actions() {
        for w in ["header-backup", "move", "close", "secrets-fix"] {
            assert_eq!(Action::parse(w).unwrap().word(), w);
        }
        assert!(Action::parse("init").is_none());
    }

    #[test]
    fn usage() {
        assert_eq!(VaultState::from_usage("state\topen\n"), VaultState::Open);
        assert_eq!(
            VaultState::from_usage("x\ty\nstate\tclosed\n"),
            VaultState::Closed
        );
        for s in ["", "state\tweird\n", "state\n"] {
            assert_eq!(VaultState::from_usage(s), VaultState::Absent, "{s:?}");
        }
    }

    #[test]
    fn plans_with_an_open_vault() {
        let h = FakeHost::new("open");
        let backup = plan(&Action::HeaderBackup, &paths(), &h).unwrap();
        assert_eq!(backup.heading, "save the LUKS header of the vault");
        assert_eq!(backup.command, "hs vault header-backup");
        assert_eq!(backup.job.argv, ["bash", "/s/vault.sh", "header-backup"]);
        assert!(backup.confirm_name.is_none() && backup.dangers.is_empty() && !backup.long);
        assert!(backup.note.unwrap().starts_with("Keep a copy elsewhere"));

        let move_usual = plan(&Action::Move(vec![]), &paths(), &h).unwrap();
        assert_eq!(move_usual.command, "hs vault move ");
        assert_eq!(
            move_usual.steps[0],
            "copy the usual secrets that exist into the vault, check the copy, overwrite the old file and leave a link at the old path"
        );
        assert_eq!(move_usual.job.slug, "vault-move");
        assert_eq!(move_usual.job.argv, ["bash", "/s/vault.sh", "move"]);

        let move_named = plan(&Action::Move(vec![name("a"), name("b.c")]), &paths(), &h).unwrap();
        assert_eq!(move_named.command, "hs vault move a b.c");
        assert!(move_named.steps[0].starts_with("copy a b.c into the vault"));
        assert_eq!(
            move_named.job.argv,
            ["bash", "/s/vault.sh", "move", "a", "b.c"]
        );

        let close = plan(&Action::Close, &paths(), &h).unwrap();
        assert_eq!(close.confirm_name, Some("close"));
        assert_eq!(close.dangers.len(), 1);
        assert!(close.note.is_none());
        assert_eq!(close.command, "hs vault close --yes");
        assert_eq!(close.job.description, "hs vault close");

        let fix = plan(&Action::SecretsFix, &paths(), &h).unwrap();
        assert_eq!(fix.command, "hs secrets fix");
        assert_eq!(fix.job.slug, "vault-secrets-fix");
        assert_eq!(fix.job.description, "hs vault secrets-fix");
        assert_eq!(fix.job.argv, ["bash", "/s/secrets.sh", "fix"]);
    }

    // every field of every plan: a changed word shows up in one of these four

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_string()).collect()
    }

    fn planned(action: &Action) -> Plan {
        plan(action, &paths(), &FakeHost::new("open")).unwrap()
    }

    #[test]
    fn header_backup_plan_has_fixed_text() {
        assert_eq!(
            planned(&Action::HeaderBackup),
            Plan {
                heading: "save the LUKS header of the vault",
                steps: words(&[
                    "write the header to /var/lib/hs/vault-header (mode 600, part of the host backup)"
                ]),
                dangers: vec![],
                note: Some(
                    "Keep a copy elsewhere too: with the header and the passphrase the vault opens even when the partition is damaged."
                ),
                command: "hs vault header-backup".into(),
                confirm_name: None,
                long: false,
                job: job(
                    "vault-header-backup",
                    "hs vault header-backup",
                    words(&["bash", "/s/vault.sh", "header-backup"]),
                ),
            }
        );
    }

    #[test]
    fn move_plan_has_fixed_text() {
        assert_eq!(
            planned(&Action::Move(vec![name("a"), name("b.c")])),
            Plan {
                heading: "move secrets into the vault",
                steps: words(&[
                    "copy a b.c into the vault, check the copy, overwrite the old file and leave a link at the old path"
                ]),
                dangers: vec![],
                note: Some("Safe to run again: what is in the vault already is skipped."),
                command: "hs vault move a b.c".into(),
                confirm_name: None,
                long: false,
                job: job(
                    "vault-move",
                    "hs vault move",
                    words(&["bash", "/s/vault.sh", "move", "a", "b.c"]),
                ),
            }
        );
    }

    #[test]
    fn close_plan_has_fixed_text() {
        assert_eq!(
            planned(&Action::Close),
            Plan {
                heading: "close the vault",
                steps: words(&["close the vault; it is refused while something uses it"]),
                dangers: vec![
                    "Everything that needs a secret (the backup password, the router key, the domain database) waits until the unlock."
                ],
                note: None,
                command: "hs vault close --yes".into(),
                confirm_name: Some("close"),
                long: false,
                job: job(
                    "vault-close",
                    "hs vault close",
                    words(&["bash", "/s/vault.sh", "close", "--yes"]),
                ),
            }
        );
    }

    #[test]
    fn secrets_fix_plan_has_fixed_text() {
        assert_eq!(
            planned(&Action::SecretsFix),
            Plan {
                heading: "set root-only permissions on the secrets",
                steps: words(&[
                    "make the files that hold secrets readable by root only (the content of the vault is not touched)"
                ]),
                dangers: vec![],
                note: None,
                command: "hs secrets fix".into(),
                confirm_name: None,
                long: false,
                job: job(
                    "vault-secrets-fix",
                    "hs vault secrets-fix",
                    words(&["bash", "/s/secrets.sh", "fix"]),
                ),
            }
        );
    }

    #[test]
    fn refuses_when_the_vault_is_closed() {
        let h = FakeHost::new("closed");
        let refused = |a: &Action| plan(a, &paths(), &h).unwrap_err();
        let unlock = "The vault is closed: unlock it first (the unlock page, or hs unlock).";
        assert_refused(&refused(&Action::HeaderBackup), unlock);
        assert_refused(&refused(&Action::Move(vec![])), unlock);
        assert_refused(&refused(&Action::Close), "The vault is closed already.");
        assert!(plan(&Action::SecretsFix, &paths(), &h).is_ok());
        assert_eq!(h.calls.borrow().len(), 3);
    }

    #[test]
    fn secrets_fix_never_asks_the_vault() {
        let h = FakeHost::new("");
        assert!(plan(&Action::SecretsFix, &paths(), &h).is_ok());
        assert!(h.calls.borrow().is_empty());
    }

    #[test]
    fn refuses_without_a_vault() {
        let h = FakeHost::new("");
        assert_refused(
            &plan(&Action::Close, &paths(), &h).unwrap_err(),
            "There is no vault on this server (hs vault init).",
        );
    }

    #[test]
    fn close_needs_the_typed_word() {
        let h = FakeHost::new("open");
        for c in [None, Some("nope")] {
            assert_refused(
                &start(&Action::Close, c, &paths(), &h).unwrap_err(),
                "type the word to confirm: close",
            );
        }
        assert!(h.jobs.borrow().is_empty());
        assert_eq!(
            start(&Action::Close, Some("close"), &paths(), &h).unwrap(),
            "hs-job-1"
        );
        let jobs = h.jobs.borrow();
        assert_eq!(jobs[0].slug, "vault-close");
        assert_eq!(jobs[0].argv, ["bash", "/s/vault.sh", "close", "--yes"]);
    }

    #[test]
    fn state_comes_before_the_typed_word() {
        let h = FakeHost::new("closed");
        assert_refused(
            &start(&Action::Close, None, &paths(), &h).unwrap_err(),
            "The vault is closed already.",
        );
    }

    #[test]
    fn a_job_error_is_failed() {
        let mut h = FakeHost::new("open");
        h.is_job_failing = true;
        let error = start(&Action::HeaderBackup, None, &paths(), &h).unwrap_err();
        assert!(
            matches!(&error, Error::Failed(reason) if reason.message() == "the job could not be started"),
            "{error:?}"
        );
    }
}
