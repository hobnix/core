//! What the reads of the services ask beyond this program (scripts/services.sh): the provider script of the reverse proxy, the DNS records,
//! and for a dashboard value the stored API key and the service that answers. Every method only reads.

use super::SystemName;
use super::config::{Config, holds_secret};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// A provider asks the proxy, which may sit in a container: what a `sys` read gets.
const PROVIDER_LIMIT: Duration = Duration::from_secs(30);
/// `timeout 20` around `dns.sh raw`.
const DNS_LIMIT: Duration = Duration::from_secs(20);
/// `curl -m 3`, and a little more to be started and read.
const FETCH_LIMIT: Duration = Duration::from_secs(5);
/// `curl --max-filesize 1048576`.
const BODY_LIMIT: usize = 1 << 20;
const OUTPUT_LIMIT: usize = 4 << 20;

/// What a provider can be asked without changing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProviderQuestion {
    /// `info`: what the proxy is.
    Info,
    /// `list`: its routes.
    Routes,
    /// `owned-list`: the routes hs made or adopted.
    Owned,
    /// `specs`: what hs wrote into the host files.
    Specs,
    /// `check`: whether the proxy tells one story.
    Check,
}

impl ProviderQuestion {
    /// The verb of the provider script.
    pub fn verb(self) -> &'static str {
        match self {
            ProviderQuestion::Info => "info",
            ProviderQuestion::Routes => "list",
            ProviderQuestion::Owned => "owned-list",
            ProviderQuestion::Specs => "specs",
            ProviderQuestion::Check => "check",
        }
    }
}

/// The stored key a dashboard value needs, as it can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFile {
    /// The file is there.
    Present,
    /// A link that leads nowhere: the vault it is kept in may be closed.
    Dangling,
    /// Nothing is there.
    Absent,
}

/// What the reads of the services ask for.
pub trait Proxy: fmt::Debug + Send + Sync {
    /// Read. Whether there is a provider script for this variant.
    fn has_provider(&self, variant: &str) -> bool;

    /// Read. The answer of the provider; None when it fails.
    fn ask(&self, variant: &str, question: ProviderQuestion) -> Option<String>;

    /// Read. The DNS records (`dns.sh raw`); empty when there is no answer.
    fn dns_records(&self) -> String;

    /// Read. What is kept under this secret name.
    fn key_file(&self, secret: &str) -> KeyFile;

    /// Read. The body of `url`, with the kept key sent as `auth` says. None when the key has no usable form or nothing answered. The key
    /// goes to `curl` on its input, never into its arguments.
    fn fetch(&self, url: &str, key: Option<(&str, &str)>) -> Option<String>;
}

/// The [`Proxy`] of this machine.
#[derive(Debug)]
pub(crate) struct ProxyScripts {
    providers: Option<PathBuf>,
    dns_script: Option<String>,
    state: PathBuf,
    bash: Option<Program>,
    curl: Option<Program>,
    search_path: OsString,
    environment: Vec<(String, OsString)>,
}

impl ProxyScripts {
    pub(crate) fn new(config: &Config) -> ProxyScripts {
        let below = |folder: &str| {
            config
                .scripts_folder()
                .map(|scripts| PathBuf::from(scripts).join(folder))
        };
        let providers = config
            .filled("HS_PROVIDER_DIR")
            .map(PathBuf::from)
            .or_else(|| below("providers"));
        let dns_script = config
            .filled("HS_DNS_SH")
            .map(str::to_string)
            .or_else(|| below("dns.sh").map(|path| path.display().to_string()));
        // a provider reads its own knobs, as when services.sh starts it; no secret goes along
        let environment = config
            .all_text_names()
            .filter(|(name, _)| !holds_secret(name) && !matches!(*name, "HS_PLAIN" | "HS_LANG"))
            .map(|(name, value)| (name.to_string(), value.to_os_string()))
            .chain([
                ("HS_PLAIN".into(), "1".into()),
                ("HS_LANG".into(), "en".into()),
            ])
            .collect();
        ProxyScripts {
            providers: providers.map(|folder| folder.join("reverse-proxy")),
            dns_script,
            state: config.state_folder(),
            bash: config.program("bash"),
            curl: config.program(config.filled("HS_CURL").unwrap_or("curl")),
            search_path: config.search_path().to_os_string(),
            environment,
        }
    }

    fn script_of(&self, variant: &str) -> Option<PathBuf> {
        // a variant is a plain word: it can name no file outside the folder
        let is_word = !variant.is_empty()
            && variant
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-');
        let script = self.providers.as_ref()?.join(format!("{variant}.sh"));
        (is_word && script.is_file()).then_some(script)
    }

    fn output(
        &self,
        program: Option<&Program>,
        args: &[&str],
        input: Option<&Secret>,
        limit: Duration,
        most: usize,
    ) -> Option<String> {
        let env: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .collect();
        let call = Call {
            program: program?,
            args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: input.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(limit),
            output_limit: most,
            run_as: None,
        };
        let done = process::run(&call, SystemName::Gateway, "run", "a service read").ok()?;
        (done.code == Some(0) && !done.is_stdout_cut)
            .then(|| String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

/// The `curl` configuration of the header; None for a key of another form.
fn header_config(auth: &str, key: &str) -> Option<Secret> {
    let usable = (8..=200).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    if !usable {
        return None;
    }
    let header = match auth {
        "mediabrowser" => format!("Authorization: MediaBrowser Token=\\\"{key}\\\""),
        "x-api-key" => format!("X-Api-Key: {key}"),
        "bearer" => format!("Authorization: Bearer {key}"),
        _ => String::new(),
    };
    Some(Secret::new(format!("header = \"{header}\"\n")))
}

impl Proxy for ProxyScripts {
    fn has_provider(&self, variant: &str) -> bool {
        self.script_of(variant).is_some()
    }

    fn ask(&self, variant: &str, question: ProviderQuestion) -> Option<String> {
        let script = self.script_of(variant)?;
        let args = [script.to_str()?, question.verb()];
        self.output(
            self.bash.as_ref(),
            &args,
            None,
            PROVIDER_LIMIT,
            OUTPUT_LIMIT,
        )
    }

    fn dns_records(&self) -> String {
        let records = self.dns_script.as_deref().and_then(|script| {
            self.output(
                self.bash.as_ref(),
                &[script, "raw"],
                None,
                DNS_LIMIT,
                OUTPUT_LIMIT,
            )
        });
        records.unwrap_or_default()
    }

    fn key_file(&self, secret: &str) -> KeyFile {
        let path = self.state.join(secret);
        if fs::metadata(&path).is_ok() {
            KeyFile::Present
        } else if fs::symlink_metadata(&path).is_ok_and(|data| data.is_symlink()) {
            KeyFile::Dangling
        } else {
            KeyFile::Absent
        }
    }

    fn fetch(&self, url: &str, key: Option<(&str, &str)>) -> Option<String> {
        let header = match key {
            Some((secret, auth)) => {
                let text = fs::read_to_string(self.state.join(secret)).ok()?;
                Some(header_config(
                    auth,
                    text.lines().next().unwrap_or_default(),
                )?)
            }
            None => None,
        };
        let mut args = vec![
            "-s",
            "-f",
            "-m",
            "3",
            "--max-filesize",
            "1048576",
            "--proto",
            "=http,https",
            "--max-redirs",
            "0",
        ];
        if header.is_some() {
            args.extend(["-K", "-"]);
        }
        if url.starts_with("https://") {
            args.push("-k");
        }
        args.extend(["--", url]);
        self.output(
            self.curl.as_ref(),
            &args,
            header.as_ref(),
            FETCH_LIMIT,
            BODY_LIMIT,
        )
    }
}
