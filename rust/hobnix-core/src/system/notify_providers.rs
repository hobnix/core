//! The providers of the notification channels, read only (ADR 0036 SA1, ADR 0044 H7): the small programs `scripts/notify/<provider>.sh`. Here
//! only their own description is asked (`fields` and `caps`); neither needs a secret, and nothing is sent.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// A provider answers at once; a hung one is stopped after this (`HS_NOTIFY_TIMEOUT` of the script, 20 seconds).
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

    /// Read. What the provider called `name` says about itself; None when there is no such provider (the name is not `[a-z][a-z0-9-]*` or
    /// there is no file of it).
    ///
    /// # Errors
    /// None today.
    fn describe(&self, name: &str) -> Result<Option<ProviderInfo>, SystemError>;
}

/// The [`NotifyProviders`] of this machine.
#[derive(Debug)]
pub(crate) struct ProviderScripts {
    folder: Option<PathBuf>,
    bash: Option<Program>,
    search_path: OsString,
    time_limit: Duration,
    /// `NTFY_HOST` and `NTFY_TIMEOUT`, which `ntfy.sh` reads: a provider that sends gets them when they are set. They hold no secret.
    sending: Vec<(&'static str, OsString)>,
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
            time_limit: config
                .filled("HS_NOTIFY_TIMEOUT")
                .and_then(|text| text.parse().ok())
                .map_or(TIME_LIMIT, Duration::from_secs),
            sending: config
                .named(["NTFY_HOST", "NTFY_TIMEOUT"])
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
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

    /// What the provider printed for `word`, and whether it ended well. None when it cannot run. `settings` are the settings of a channel:
    /// the provider gets them as lines on its input, never in its environment (`scripts/lib/channel-stdin.sh`).
    pub(crate) fn ask(
        &self,
        name: &str,
        word: &str,
        settings: Option<&Secret>,
    ) -> Option<(String, bool)> {
        let program = self.bash.as_ref()?;
        let script = self.folder.as_ref()?.join(format!("{name}.sh"));
        let script = script.to_str()?;
        let marker = [("HS_CHANNEL_STDIN", OsStr::new("1"))];
        let call = Call {
            program,
            args: &[script, word],
            search_path: &self.search_path,
            env: if settings.is_some() { &marker } else { &[] },
            streams: Streams::Unkept {
                stdin: settings.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(self.time_limit),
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
pub(crate) fn is_provider_name(name: &str) -> bool {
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
            .map(|name| self.info(name))
            .collect())
    }

    fn describe(&self, name: &str) -> Result<Option<ProviderInfo>, SystemError> {
        let is_file = self.folder.as_ref().is_some_and(|folder| {
            fs::metadata(folder.join(format!("{name}.sh"))).is_ok_and(|meta| meta.is_file())
        });
        Ok((is_provider_name(name) && is_file).then(|| self.info(name.to_string())))
    }
}

impl ProviderScripts {
    /// `bash <provider>.sh check` with these settings and nothing sent: whether it ended well, and what it said on its error output. The text
    /// settings of the script (`env CH_<key>=<value>`) go in the environment when none is a secret, so that the message of the provider is kept;
    /// with a secret among them all go on the input as lines (`HS_CHANNEL_STDIN`), and the error output is kept as one line with every secret
    /// taken out of it (the process runner's scrubbed mode), empty when nothing is left. None when the provider cannot run.
    pub(crate) fn check_settings(
        &self,
        name: &str,
        texts: &[(String, String)],
        secrets: &[(String, Secret)],
    ) -> Option<(bool, String)> {
        let program = self.bash.as_ref()?;
        let script = self.folder.as_ref()?.join(format!("{name}.sh"));
        let script = script.to_str()?;
        if secrets.is_empty() {
            let names: Vec<String> = texts.iter().map(|(key, _)| format!("CH_{key}")).collect();
            let env: Vec<(&str, &OsStr)> = names
                .iter()
                .zip(texts)
                .map(|(variable, (_, value))| (variable.as_str(), OsStr::new(value.as_str())))
                .collect();
            let call = Call {
                program,
                args: &[script, "check"],
                search_path: &self.search_path,
                env: &env,
                streams: Streams::KeptErrors,
                time_limit: Some(self.time_limit),
                output_limit: OUTPUT_LIMIT,
                run_as: None,
            };
            let finished = process::run(&call, SystemName::Notify, "run", name).ok()?;
            let said = String::from_utf8_lossy(&finished.stderr)
                .trim_end_matches('\n')
                .to_string();
            return Some((finished.code == Some(0), said));
        }
        let lines: Vec<String> = texts
            .iter()
            .map(|(key, value)| format!("{key}={value}\n"))
            .chain(
                secrets
                    .iter()
                    .map(|(key, value)| format!("{key}={}\n", value.expose())),
            )
            .collect();
        let masks: Vec<Secret> = secrets
            .iter()
            .map(|(_, value)| Secret::new(value.expose()))
            .collect();
        self.check_input(name, &Secret::new(lines.concat()), &masks)
    }

    /// `check` with the settings as lines on the input, and what it said as one line with every mask taken out.
    pub(crate) fn check_input(
        &self,
        name: &str,
        input: &Secret,
        masks: &[Secret],
    ) -> Option<(bool, String)> {
        let program = self.bash.as_ref()?;
        let script = self.folder.as_ref()?.join(format!("{name}.sh"));
        let script = script.to_str()?;
        let marker = [("HS_CHANNEL_STDIN", OsStr::new("1"))];
        let call = Call {
            program,
            args: &[script, "check"],
            search_path: &self.search_path,
            env: &marker,
            streams: Streams::SecretScrubbed {
                stdin: input,
                masks,
            },
            time_limit: Some(self.time_limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Notify, "run", name).ok()?;
        // what is left of the error output is one scrubbed line; `-` says there is nothing to show
        let said = String::from_utf8_lossy(&finished.stderr).into_owned();
        Some((
            finished.code == Some(0),
            if said == "-" { String::new() } else { said },
        ))
    }

    /// `bash <provider>.sh send <priority> <title> <message>` with the settings on the input (`HS_CHANNEL_STDIN`). Whether it ended well, and
    /// the one scrubbed line of its error output (empty when nothing is left). None when the provider cannot run.
    pub(crate) fn send(
        &self,
        name: &str,
        input: &Secret,
        masks: &[Secret],
        delivery: &super::notify_channels::Delivery<'_>,
    ) -> Option<(bool, String)> {
        let program = self.bash.as_ref()?;
        let script = self.folder.as_ref()?.join(format!("{name}.sh"));
        let script = script.to_str()?;
        let mut env = vec![("HS_CHANNEL_STDIN", OsStr::new("1"))];
        env.extend(
            self.sending
                .iter()
                .map(|(variable, value)| (*variable, value.as_os_str())),
        );
        let call = Call {
            program,
            args: &[
                script,
                "send",
                delivery.priority,
                delivery.title,
                delivery.message,
            ],
            search_path: &self.search_path,
            env: &env,
            streams: Streams::SecretScrubbed {
                stdin: input,
                masks,
            },
            time_limit: Some(self.time_limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Notify, "run", name).ok()?;
        let said = String::from_utf8_lossy(&finished.stderr).into_owned();
        Some((
            finished.code == Some(0),
            if said == "-" { String::new() } else { said },
        ))
    }

    fn info(&self, name: String) -> ProviderInfo {
        let fields = self
            .ask(&name, "fields", None)
            .map(|(text, _)| text)
            .unwrap_or_default();
        let caps = self
            .ask(&name, "caps", None)
            .filter(|(_, good)| *good)
            .map(|(text, _)| text.trim_end_matches('\n').to_string());
        ProviderInfo { name, fields, caps }
    }
}
