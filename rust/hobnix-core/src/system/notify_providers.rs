//! The providers of the notification channels, read only (ADR 0036 SA1, ADR 0044 H7): the small programs `scripts/notify/<provider>.sh`. Here
//! only their own description is asked (`fields` and `caps`); neither needs a secret, and nothing is sent.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// A provider describes itself at once; a hung one is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(20);
const OUTPUT_LIMIT: usize = 1 << 20;

/// What a provider says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderInfo {
    /// The name of the file without `.sh`: lower case words with dashes.
    pub name: String,
    /// What `fields` printed, whatever the exit code was.
    pub fields: String,
    /// What `caps` printed without its trailing newlines; None when it failed.
    pub caps: Option<String>,
}

/// The providers of the notification channels.
pub trait NotifyProviders: fmt::Debug + Send + Sync {
    /// Read. The providers in the order of their file names; a name that is not `[a-z][a-z0-9-]*` or a file that is no file is left out.
    ///
    /// # Errors
    /// None today.
    fn providers(&self) -> Result<Vec<ProviderInfo>, SystemError>;
}

/// The [`NotifyProviders`] of this machine.
#[derive(Debug)]
pub(crate) struct ProviderScripts {
    folder: Option<PathBuf>,
    bash: Option<Program>,
    search_path: OsString,
}

impl ProviderScripts {
    /// `HS_NOTIFY_PROVIDERS` names another folder (the test knob of scripts/lib/channels.sh), else `notify` under `HS_SCRIPTS`.
    pub(crate) fn new(config: &Config) -> ProviderScripts {
        let folder = config
            .filled("HS_NOTIFY_PROVIDERS")
            .map(PathBuf::from)
            .or_else(|| config.script_path("notify"));
        ProviderScripts {
            folder,
            bash: config.program("bash"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// The names of the provider files, in the order of the bytes.
    fn names(&self) -> Vec<String> {
        let Some(entries) = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok())
        else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".sh")?.to_string();
                // `[ -f file ]`: a regular file, also behind a link
                let is_file = fs::metadata(entry.path()).is_ok_and(|meta| meta.is_file());
                (is_file && is_provider_name(&stem)).then_some(stem)
            })
            .collect();
        names.sort();
        names
    }

    /// What the provider printed for `word`, and whether it ended well. None when it cannot run.
    fn ask(&self, name: &str, word: &str) -> Option<(String, bool)> {
        let program = self.bash.as_ref()?;
        let script = self.folder.as_ref()?.join(format!("{name}.sh"));
        let script = script.to_str()?;
        let call = Call {
            program,
            args: &[script, word],
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Notify, "run", name).ok()?;
        Some((
            String::from_utf8_lossy(&finished.stdout).into_owned(),
            finished.code == Some(0),
        ))
    }
}

/// `chan_provider_ok`: `^[a-z][a-z0-9-]*$`.
fn is_provider_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

impl NotifyProviders for ProviderScripts {
    fn providers(&self) -> Result<Vec<ProviderInfo>, SystemError> {
        Ok(self
            .names()
            .into_iter()
            .map(|name| {
                let fields = self
                    .ask(&name, "fields")
                    .map(|(text, _)| text)
                    .unwrap_or_default();
                let caps = self
                    .ask(&name, "caps")
                    .filter(|(_, good)| *good)
                    .map(|(text, _)| text.trim_end_matches('\n').to_string());
                ProviderInfo { name, fields, caps }
            })
            .collect())
    }
}
