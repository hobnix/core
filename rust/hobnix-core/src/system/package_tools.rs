//! What the removal of a package asks of the scripts that are the one place of their rules: the secrets (lib/pkg-secret.sh, the only
//! way in), the option keys (schema-gen.py) and the copy of a Nix module in the checkout (`pkg.py unvendor`).

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Finished, Streams};
use super::program::Program;
use crate::Secret;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

const TIME_LIMIT: Duration = Duration::from_mins(2);
const OUTPUT_LIMIT: usize = 1 << 16;
/// The checkout that `vendor/` lives in, when `HS_NIXOS_DIR` does not name another.
const CHECKOUT: &str = "/etc/nixos";
/// What the scripts read from the caller's environment.
const ENVIRONMENT: [&str; 13] = [
    "HOME",
    "HS_LANG",
    "HS_NIXOS_DIR",
    "HS_PACKAGES_DIR",
    "HS_PACKAGES_ROOT",
    "HS_PKG_SECRET_LOG",
    "HS_PLAIN",
    "HS_SETTINGS_DIR",
    "HS_STATE_DIR",
    "HS_TESTING",
    "HS_VAULT_DIR",
    "HS_VAULT_OPEN",
    "LC_ALL",
];

/// A kept secret of a package.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeptSecret {
    /// Its name; never its value.
    pub name: String,
    /// Whether the closed vault holds it, so that it cannot be removed now.
    pub is_locked: bool,
}

/// What there is of a declared secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretFacts {
    /// `line` for one line, else text.
    pub kind: String,
    /// Whether a value is kept already.
    pub is_set: bool,
    /// The vault: `none`, `open` or `closed`.
    pub vault: String,
}

/// The scripts of the packages that are the one place of their rules.
pub trait PackageTools: fmt::Debug + Send + Sync {
    /// Read. The names of the secrets kept for the package (`pkg-secret.sh names` and `locked`).
    ///
    /// # Errors
    /// When the script cannot run or does not succeed.
    fn secrets(&self, package: &str) -> Result<Vec<KeptSecret>, SystemError>;

    /// Change. Removes every secret of the package (`pkg-secret.sh drop`).
    ///
    /// # Errors
    /// When the script cannot run or does not succeed, as for a closed vault.
    fn drop_secrets(&self, package: &str) -> Result<(), SystemError>;

    /// Change. Remembers the option keys of a package whose folder is about to go (`schema-gen.py overlay retire`).
    ///
    /// # Errors
    /// When the script cannot run or does not succeed.
    fn retire_options(&self, package: &str) -> Result<(), SystemError>;

    /// Change. Takes the copy of its Nix module out of the checkout (`pkg.py unvendor`).
    ///
    /// # Errors
    /// When the script cannot run or does not succeed.
    fn unvendor(&self, package: &str) -> Result<(), SystemError>;

    /// Change. Writes the generated capability list again (`schema-gen.py overlay write`), only where there is one. What it says about
    /// packages that clash is returned, one line each; the files are written then too.
    ///
    /// # Errors
    /// When the script cannot run or fails for another reason.
    fn refresh_options(&self) -> Result<Vec<String>, SystemError>;

    /// Read. What the script says of a secret the package declares (`pkg-secret.sh check`); None when it declares none of that name.
    ///
    /// # Errors
    /// When the script cannot run.
    fn secret_facts(&self, package: &str, secret: &str)
    -> Result<Option<SecretFacts>, SystemError>;

    /// Change. Sets the value of a secret (`pkg-secret.sh set`), which gets it on standard input. What the script says when it
    /// refuses the value comes back, with the value taken out of it.
    ///
    /// # Errors
    /// When the script cannot run or does not end in time.
    fn set_secret(
        &self,
        package: &str,
        secret: &str,
        value: &Secret,
    ) -> Result<Option<String>, SystemError>;
}

/// The [`PackageTools`] of this machine.
#[derive(Debug)]
pub(crate) struct ScriptTools {
    bash: Option<Program>,
    python: Option<Program>,
    search_path: OsString,
    scripts: Option<String>,
    state: PathBuf,
    checkout: String,
    environment: Vec<(&'static str, OsString)>,
}

impl ScriptTools {
    pub(crate) fn new(config: &Config) -> ScriptTools {
        ScriptTools {
            bash: config.program("bash"),
            python: config.program(config.filled("HS_PYTHON").unwrap_or("python3")),
            search_path: config.search_path().to_os_string(),
            scripts: config.scripts_folder().map(str::to_string),
            state: config.state_folder(),
            checkout: config
                .filled("HS_NIXOS_DIR")
                .unwrap_or(CHECKOUT)
                .to_string(),
            environment: config
                .named(ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
        }
    }

    /// `<program> [-I] <scripts>/<file> <args>`.
    fn run(
        &self,
        program: Option<&Program>,
        before: &[&str],
        file: &str,
        args: &[&str],
    ) -> Result<Finished, SystemError> {
        self.run_with(program, before, file, args, Streams::KeptErrors)
    }

    fn run_with(
        &self,
        program: Option<&Program>,
        before: &[&str],
        file: &str,
        args: &[&str],
        streams: Streams<'_>,
    ) -> Result<Finished, SystemError> {
        let missing = |object: &str| failure(object, SystemErrorKind::NotFound);
        let folder = self.scripts.as_ref().ok_or_else(|| missing("HS_SCRIPTS"))?;
        let program = program.ok_or_else(|| missing(file))?;
        let script = format!("{folder}/{file}");
        let mut all: Vec<&str> = before.to_vec();
        all.push(&script);
        all.extend_from_slice(args);
        let mut environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        environment.push(("PYTHONUTF8", OsStr::new("1")));
        process::run(
            &Call {
                program,
                args: &all,
                search_path: &self.search_path,
                env: &environment,
                streams,
                time_limit: Some(TIME_LIMIT),
                output_limit: OUTPUT_LIMIT,
                run_as: None,
            },
            SystemName::Scripts,
            "remove",
            file,
        )
    }

    fn secret_lines(&self, verb: &str, package: &str) -> Result<String, SystemError> {
        let args = [verb, package];
        let finished = self.run(self.bash.as_ref(), &[], "lib/pkg-secret.sh", &args)?;
        succeeded(&finished, "lib/pkg-secret.sh")?;
        Ok(String::from_utf8_lossy(&finished.stdout).into_owned())
    }

    fn overlay(&self, args: &[&str]) -> Result<Finished, SystemError> {
        let packages = self.state.join("packages/current").display().to_string();
        let out = self.state.join("generated").display().to_string();
        let mut all = vec!["overlay"];
        all.extend_from_slice(args);
        all.extend(["--packages", &packages, "--out", &out]);
        self.run(self.python.as_ref(), &[], "schema-gen.py", &all)
    }
}

fn failure(object: &str, kind: SystemErrorKind) -> SystemError {
    SystemError::new(SystemName::Scripts, "remove", object.to_string(), kind)
}

fn succeeded(finished: &Finished, object: &str) -> Result<(), SystemError> {
    if finished.code == Some(0) {
        Ok(())
    } else {
        Err(failure(object, SystemErrorKind::Exited(finished.code)))
    }
}

impl PackageTools for ScriptTools {
    fn secret_facts(
        &self,
        package: &str,
        secret: &str,
    ) -> Result<Option<SecretFacts>, SystemError> {
        let args = ["check", package, secret];
        let finished = self.run(self.bash.as_ref(), &[], "lib/pkg-secret.sh", &args)?;
        let said = String::from_utf8_lossy(&finished.stdout);
        let mut fields = said.trim_end().split('\t');
        let facts = (|| {
            Some(SecretFacts {
                kind: fields.next().filter(|kind| !kind.is_empty())?.to_string(),
                is_set: fields.next()? == "ok",
                vault: fields.next()?.to_string(),
            })
        })();
        Ok(facts.filter(|_| finished.code == Some(0)))
    }

    fn set_secret(
        &self,
        package: &str,
        secret: &str,
        value: &Secret,
    ) -> Result<Option<String>, SystemError> {
        let masks = [Secret::new(value.expose())];
        let streams = Streams::SecretScrubbed {
            stdin: value,
            masks: &masks,
        };
        let args = ["set", package, secret];
        let finished =
            self.run_with(self.bash.as_ref(), &[], "lib/pkg-secret.sh", &args, streams)?;
        if finished.code == Some(0) {
            return Ok(None);
        }
        let said = String::from_utf8_lossy(&finished.stderr).trim().to_string();
        Ok(Some(if said.is_empty() {
            "the value was not stored".to_string()
        } else {
            said
        }))
    }

    fn secrets(&self, package: &str) -> Result<Vec<KeptSecret>, SystemError> {
        let names = self.secret_lines("names", package)?;
        let locked = self.secret_lines("locked", package)?;
        Ok(names
            .lines()
            .map(|name| KeptSecret {
                name: name.to_string(),
                is_locked: locked.lines().any(|line| line == name),
            })
            .collect())
    }

    fn drop_secrets(&self, package: &str) -> Result<(), SystemError> {
        self.secret_lines("drop", package).map(drop)
    }

    fn retire_options(&self, package: &str) -> Result<(), SystemError> {
        let finished = self.overlay(&["retire", package])?;
        succeeded(&finished, "schema-gen.py")
    }

    fn unvendor(&self, package: &str) -> Result<(), SystemError> {
        let args = ["unvendor", package, "--to", &self.checkout];
        let finished = self.run(self.python.as_ref(), &["-I"], "pkg.py", &args)?;
        succeeded(&finished, "pkg.py")
    }

    fn refresh_options(&self) -> Result<Vec<String>, SystemError> {
        if !self.state.join("generated/capabilities.tsv").is_file() {
            return Ok(Vec::new());
        }
        let finished = self.overlay(&["write"])?;
        if finished.code == Some(0) {
            return Ok(Vec::new());
        }
        let said = String::from_utf8_lossy(&finished.stderr);
        let lines: Vec<String> = said
            .lines()
            .map(|line| line.trim_end_matches('\r').to_string())
            .filter(|line| !line.is_empty())
            .collect();
        let is_a_clash =
            |line: &String| line.contains(": option ") && line.contains(" is also defined by ");
        if !lines.is_empty() && lines.iter().all(is_a_clash) {
            Ok(lines)
        } else {
            Err(failure(
                "schema-gen.py",
                SystemErrorKind::Exited(finished.code),
            ))
        }
    }
}
