//! What a package bundle needs of the machine beside the packages: the network, the copy of a Nix module into the checkout and the
//! rebuild. Each stays the script that is the one place of its rules (`lib/netcheck.sh`, `pkg.py vendor`, `rebuild.sh`).

use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use super::{Config, SystemError, SystemErrorKind, SystemName};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::File;
use std::path::PathBuf;
use std::time::Duration;

const TIME_LIMIT: Duration = Duration::from_mins(2);
const OUTPUT_LIMIT: usize = 64 * 1024;
const CHECKOUT: &str = "/etc/nixos";
/// What lib/netcheck.sh, `pkg.py` and rebuild.sh with what it runs (`nixos-rebuild`, the checks, the disks, the locks) read from
/// their environment.
const ENVIRONMENT: &[&str] = &[
    "HOBNIX_BIN",
    "HOBNIX_LOG",
    "HOME",
    "HS_BULK_HELD",
    "HS_BUNDLE_NET",
    "HS_CURRENT_SYSTEM",
    "HS_ILOCK_DIR",
    "HS_JOB_ID",
    "HS_JOB_UNIT",
    "HS_LANG",
    "HS_LOCK",
    "HS_LOCKED_MARKER",
    "HS_LOCK_ADMIN",
    "HS_MACHINE_FILE",
    "HS_NETCHECK_HOST",
    "HS_NIXOS_DIR",
    "HS_PACKAGES_ROOT",
    "HS_REBUILD",
    "HS_RUN_DIR",
    "HS_STATE_DIR",
    "HS_SYS_NET",
    "LOCALE_ARCHIVE",
    "NIXOS_CONFIG",
    "NIX_PATH",
    "NIX_REMOTE",
    "NIX_SSL_CERT_FILE",
];
/// Takes the lock that was handed over as standard input to descriptor 9, where the script looks for it (`HS_ILOCK_HELD`), and
/// sends the output of the script where the job's own goes.
const WITH_LOCK: &str =
    r#"exec 9<&0 </dev/null 1>&2; export HS_ILOCK_HELD=all:9:x; exec bash "$0""#;
const WITHOUT_LOCK: &str = r#"exec </dev/null 1>&2; exec bash "$0""#;

/// Where the copy of a Nix module came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorSource {
    /// The repository.
    pub repository: String,
    /// The tag of the release.
    pub tag: String,
    /// Its commit.
    pub commit: String,
    /// The folder of the package in the repository, whose git tree the lock records.
    pub path: String,
}

/// The scripts a bundle uses.
pub trait BundleTools: fmt::Debug + Send + Sync {
    /// Read. Whether the server has the network a bundle needs (`netcheck_ok`).
    ///
    /// # Errors
    /// When the script cannot run.
    fn is_online(&self) -> Result<bool, SystemError>;

    /// Change. Copies the Nix module of the installed package into the checkout and records it in the lock (`pkg.py vendor`).
    /// What the script says when it refuses comes back.
    ///
    /// # Errors
    /// When the script cannot run or does not end in time.
    fn vendor(&self, folder: &str, source: &VendorSource) -> Result<Option<String>, SystemError>;

    /// Change. Runs rebuild.sh, which writes to the job's log; `lock` is the held lock over all instances, which the script then
    /// does not take itself. False when the rebuild failed. No time limit: a build can take hours, and killing it could leave a
    /// switch half done.
    ///
    /// # Errors
    /// When the script cannot be started.
    fn rebuild(&self, lock: Option<&File>) -> Result<bool, SystemError>;
}

/// The [`BundleTools`] of this machine.
#[derive(Debug)]
pub(crate) struct ScriptBundleTools {
    bash: Option<Program>,
    python: Option<Program>,
    git: Option<Program>,
    /// `<state>/packages/repos`, the clones of the repositories.
    clones: PathBuf,
    search_path: OsString,
    scripts: Option<String>,
    checkout: String,
    rebuild: Option<String>,
    network: Option<String>,
    environment: Vec<(&'static str, OsString)>,
}

fn missing(object: &str) -> SystemError {
    SystemError::new(
        SystemName::Scripts,
        "bundle",
        object,
        SystemErrorKind::NotFound,
    )
}

impl ScriptBundleTools {
    pub(crate) fn new(config: &Config) -> ScriptBundleTools {
        ScriptBundleTools {
            bash: config.program("bash"),
            python: config.program(config.filled("HS_PYTHON").unwrap_or("python3")),
            git: config.program("git"),
            clones: config.state_folder().join("packages/repos"),
            search_path: config.search_path().to_os_string(),
            scripts: config.scripts_folder().map(str::to_string),
            checkout: config
                .filled("HS_NIXOS_DIR")
                .unwrap_or(CHECKOUT)
                .to_string(),
            rebuild: config.filled("HS_REBUILD").map(str::to_string),
            network: config.filled("HS_BUNDLE_NET").map(str::to_string),
            environment: config
                .named(ENVIRONMENT.iter().copied())
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
        }
    }

    /// `git rev-parse <commit>:<path>` in the clone; None when it cannot be told, as the lock may go without it.
    fn tree_of(&self, source: &VendorSource) -> Result<Option<String>, SystemError> {
        let clone = self.clones.join(&source.repository).display().to_string();
        let object = format!("{}:{}", source.commit, source.path);
        let args = [
            "-C",
            &clone,
            "rev-parse",
            "--verify",
            "--end-of-options",
            &object,
        ];
        let finished = self.run(
            self.git.as_ref(),
            &args,
            Streams::KeptErrors,
            Some(TIME_LIMIT),
        )?;
        let said = String::from_utf8_lossy(&finished.stdout).trim().to_string();
        Ok(Some(said).filter(|tree| finished.code == Some(0) && !tree.is_empty()))
    }

    fn script(&self, file: &str) -> Result<String, SystemError> {
        let folder = self.scripts.as_ref().ok_or_else(|| missing("HS_SCRIPTS"))?;
        Ok(format!("{folder}/{file}"))
    }

    fn run(
        &self,
        program: Option<&Program>,
        args: &[&str],
        streams: Streams<'_>,
        time_limit: Option<Duration>,
    ) -> Result<Finished, SystemError> {
        let program = program.ok_or_else(|| missing("the interpreter"))?;
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        process::run(
            &Call {
                program,
                args,
                search_path: &self.search_path,
                env: &environment,
                streams,
                time_limit,
                output_limit: OUTPUT_LIMIT,
                run_as: None,
            },
            SystemName::Scripts,
            "bundle",
            "the script of a bundle",
        )
    }
}

impl BundleTools for ScriptBundleTools {
    fn is_online(&self) -> Result<bool, SystemError> {
        match self.network.as_deref() {
            Some("ok") => return Ok(true),
            Some("fail") => return Ok(false),
            _ => {}
        }
        let library = self.script("lib/netcheck.sh")?;
        let args = ["-c", r#". "$0" && netcheck_ok >/dev/null 2>&1"#, &library];
        let finished = self.run(
            self.bash.as_ref(),
            &args,
            Streams::KeptErrors,
            Some(TIME_LIMIT),
        )?;
        Ok(finished.code == Some(0))
    }

    fn vendor(&self, folder: &str, source: &VendorSource) -> Result<Option<String>, SystemError> {
        let script = self.script("pkg.py")?;
        let mut args = vec![
            "-I",
            &script,
            "vendor",
            "--from",
            folder,
            "--to",
            &self.checkout,
            "--repo",
            &source.repository,
            "--tag",
            &source.tag,
            "--commit",
            &source.commit,
        ];
        let tree = self.tree_of(source)?;
        if let Some(tree) = &tree {
            args.extend(["--tree", tree]);
        }
        let finished = self.run(
            self.python.as_ref(),
            &args,
            Streams::KeptErrors,
            Some(TIME_LIMIT),
        )?;
        if finished.code == Some(0) {
            return Ok(None);
        }
        let said = [&finished.stdout, &finished.stderr]
            .map(|text| String::from_utf8_lossy(text).trim().to_string())
            .join(" ");
        Ok(Some(said.trim().to_string()))
    }

    fn rebuild(&self, lock: Option<&File>) -> Result<bool, SystemError> {
        let script = match &self.rebuild {
            Some(script) => script.clone(),
            None => self.script("rebuild.sh")?,
        };
        let (command, stdin) = match lock {
            Some(lock) => (WITH_LOCK, Stdin::Handed(lock)),
            None => (WITHOUT_LOCK, Stdin::Closed),
        };
        let streams = Streams::Unkept {
            stdin,
            stderr: Stderr::Terminal,
        };
        let finished = self.run(self.bash.as_ref(), &["-c", command, &script], streams, None)?;
        Ok(finished.code == Some(0))
    }
}
