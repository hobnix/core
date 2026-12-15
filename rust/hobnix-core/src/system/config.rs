//! What the system layer takes from the environment, read once at start (ADR 0036 SA3). No other code of the core reads it.

use super::program::Program;
use super::shlex::shlex_split;
use crate::locks::LockPaths;
use crate::log::Level;
use crate::{Error, Result};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

/// The `PATH` when none is set: the one the C library searches then.
const DEFAULT_SEARCH_PATH: &str = "/bin:/usr/bin";
const DEFAULT_MACHINE_FILE: &str = "/etc/nixos/machine.toml";
const DEFAULT_PROC_ROOT: &str = "/proc";
const DEFAULT_UPTIME_FILE: &str = "/proc/uptime";
/// Under `/run`, so that a restart ends every pairing code.
const DEFAULT_REMOTE_CODES: &str = "/run/hs/remote-codes.json";
const DEFAULT_CREDENTIAL_FOLDER: &str = "/run/hs/credentials";
/// On the system disk, not in the vault: an API token works after a boot before anyone unlocks.
const DEFAULT_STATE_DIR: &str = "/var/lib/hs";
/// The lock files of scripts/lib/bulklock.sh and scripts/lib/ilock.sh.
const DEFAULT_STORAGE_LOCK: &str = "/run/hs-bulk.lock";
const DEFAULT_STORAGE_ADMIN: &str = "/run/hs-bulk.admin";
const DEFAULT_LOCK_DIR: &str = "/run/hs/lock";
/// The folder of the job records, as scripts/lib/job.sh and `hobnix job-record` find it.
const DEFAULT_JOBS_FOLDER: &str = "/var/lib/hs/jobs";
/// The poke socket of `hobnixd` (ADR 0041): under its runtime folder, root only.
const DEFAULT_DAEMON_SOCKET: &str = "/run/hobnixd/poke.sock";

/// A program and the arguments that come before those of a call, as a setting such as `HS_SYSTEMCTL` names them.
#[derive(Debug, Clone)]
pub(crate) struct CommandLine {
    pub(crate) program: Program,
    pub(crate) arguments: Vec<String>,
}

/// The settings of one start of a program, taken from its environment.
pub struct Config {
    variables: BTreeMap<OsString, OsString>,
}

/// The names only: a variable of the environment may hold a secret.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("variables", &self.variables.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Config {
    /// Reads the environment of this process, once.
    pub fn from_env() -> Config {
        Config::from_variables(std::env::vars_os())
    }

    /// The settings of these variables, as if the environment held them: for tests, which must not depend on the environment they run in.
    pub fn from_variables<Name, Value>(variables: impl IntoIterator<Item = (Name, Value)>) -> Config
    where
        Name: Into<OsString>,
        Value: Into<OsString>,
    {
        Config {
            variables: variables
                .into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
        }
    }

    /// How chatty the log is: `HOBNIX_LOG`, info when it is not set or names no level.
    pub fn log_level(&self) -> Level {
        self.text("HOBNIX_LOG")
            .and_then(Level::parse)
            .unwrap_or(Level::Info)
    }

    /// Where a server keeps its pairing codes: `HS_REMOTE_CODES` if set and not empty, else a file under `/run`.
    pub fn remote_codes_path(&self) -> PathBuf {
        self.variable("HS_REMOTE_CODES")
            .filter(|value| !value.is_empty())
            .map_or_else(|| PathBuf::from(DEFAULT_REMOTE_CODES), PathBuf::from)
    }

    /// The file of the API tokens: `HS_TOKEN_FILE` if set and not empty, else `api-tokens.json` in `HS_STATE_DIR` (default `/var/lib/hs`).
    pub fn token_file_path(&self) -> PathBuf {
        if let Some(file) = self
            .variable("HS_TOKEN_FILE")
            .filter(|value| !value.is_empty())
        {
            return PathBuf::from(file);
        }
        let folder = self
            .variable("HS_STATE_DIR")
            .filter(|value| !value.is_empty())
            .unwrap_or(OsStr::new(DEFAULT_STATE_DIR));
        PathBuf::from(folder).join("api-tokens.json")
    }

    /// The copy of `machine.toml` that `hs rebuild` keeps after a good switch: `machine.toml.built` in `HS_STATE_DIR`, else in `/var/lib/hs`
    /// (scripts/pending-rebuild.sh).
    pub(crate) fn machine_built_file(&self) -> PathBuf {
        self.state_folder().join("machine.toml.built")
    }

    /// The state folder: `HS_STATE_DIR`, else `/var/lib/hs`.
    pub(crate) fn state_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_STATE_DIR").unwrap_or(DEFAULT_STATE_DIR))
    }

    /// The folder of the runtime settings: `HS_SETTINGS_DIR`, else `settings` in the state folder (`setting_dir` of scripts/lib/setting.sh).
    pub(crate) fn settings_folder(&self) -> PathBuf {
        self.filled("HS_SETTINGS_DIR")
            .map_or_else(|| self.state_folder().join("settings"), PathBuf::from)
    }

    /// The folder of the old settings files that Nix writes: `HS_ETC_DIR`, else `/etc/hs`.
    pub(crate) fn etc_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_ETC_DIR").unwrap_or("/etc/hs"))
    }

    /// The tables of capabilities, which may not be there: the core table (`HS_CAPABILITIES_TSV`, else `lib/capabilities.tsv` of the scripts) and the
    /// one of the installed packages (`HS_CAPABILITIES_TSV_OVERLAY`, else `generated/capabilities.tsv` in the state folder).
    pub(crate) fn capability_tables(&self) -> Vec<PathBuf> {
        let core = self
            .script("HS_CAPABILITIES_TSV", "lib/capabilities.tsv")
            .map(PathBuf::from);
        let installed = self.filled("HS_CAPABILITIES_TSV_OVERLAY").map_or_else(
            || {
                self.state_folder()
                    .join("generated")
                    .join("capabilities.tsv")
            },
            PathBuf::from,
        );
        core.into_iter().chain(std::iter::once(installed)).collect()
    }

    /// The file of the capabilities the running system was built with: `HS_CAPABILITIES_FILE` if set and not empty, else `standard`
    /// (`capability_file` of scripts/lib/capability.sh).
    pub(crate) fn capabilities_file(&self, standard: &str) -> PathBuf {
        PathBuf::from(self.filled("HS_CAPABILITIES_FILE").unwrap_or(standard))
    }

    /// For a command that needs the scripts: `HS_SCRIPTS` names their folder, as `hs` exports it.
    ///
    /// # Errors
    /// `Missing` when `HS_SCRIPTS` is not set or empty.
    pub fn require_scripts(&self) -> Result<()> {
        self.scripts_folder()
            .map(|_| ())
            .ok_or_else(|| Error::missing("HS_SCRIPTS is not set (run it through hs)"))
    }

    /// The command list: `HS_REGISTRY` (the test knob of scripts/lib/registry-load.sh), else `lib/registry.tsv` of the scripts folder.
    pub fn registry_file(&self) -> Option<String> {
        self.script("HS_REGISTRY", "lib/registry.tsv")
    }

    /// The file of a registry `script` column: an absolute path as it is, else a path under the scripts folder (`HS_SCRIPTS`).
    pub fn script_path(&self, script: &str) -> Option<PathBuf> {
        if script.starts_with('/') {
            return Some(PathBuf::from(script));
        }
        self.scripts_folder()
            .map(|folder| PathBuf::from(folder).join(script))
    }

    /// The folder of the completion caches: `HS_COMPLETE_DIR`, else `/run/hs/complete` (scripts/lib/hs.sh).
    pub fn complete_dir(&self) -> PathBuf {
        self.filled("HS_COMPLETE_DIR")
            .map_or_else(|| PathBuf::from("/run/hs/complete"), PathBuf::from)
    }

    /// The text of a setting that is set and not empty (the shell's `${NAME:-}` test), for the front ends that read the same knobs as
    /// the scripts do.
    pub fn setting(&self, name: &str) -> Option<&str> {
        self.filled(name)
    }

    pub(crate) fn scripts_folder(&self) -> Option<&str> {
        self.filled("HS_SCRIPTS")
    }

    /// The vault script: `HS_VAULT`, else vault.sh of the scripts folder.
    pub(crate) fn vault_script(&self) -> Option<String> {
        self.script("HS_VAULT", "vault.sh")
    }

    /// The script that looks after the files with secrets: `HS_SECRETS`, else secrets.sh of the scripts folder.
    pub(crate) fn secrets_script(&self) -> Option<String> {
        self.script("HS_SECRETS", "secrets.sh")
    }

    /// The script of the remote shares: `HS_REMOTE`, else remote.sh of the scripts folder.
    pub(crate) fn remote_script(&self) -> Option<String> {
        self.script("HS_REMOTE", "remote.sh")
    }

    fn script(&self, setting: &str, file: &str) -> Option<String> {
        self.filled(setting).map(str::to_string).or_else(|| {
            self.scripts_folder()
                .map(|folder| format!("{folder}/{file}"))
        })
    }

    /// The `PATH` that programs are looked up in and get.
    pub(crate) fn search_path(&self) -> &OsStr {
        self.variable("PATH")
            .unwrap_or_else(|| OsStr::new(DEFAULT_SEARCH_PATH))
    }

    pub(crate) fn program(&self, name: &str) -> Option<Program> {
        Program::find(name, self.search_path())
    }

    /// `HS_SYSTEMCTL` split into words like Python's `shlex.split`, `systemctl` when it is not set. None for an unclosed quote, no
    /// word at all, or a program that is not found.
    pub(crate) fn systemctl(&self) -> Option<CommandLine> {
        self.command_line("HS_SYSTEMCTL", "systemctl")
    }

    /// `HS_SYSTEMD_RUN` split as [`Config::systemctl`] splits its setting, `systemd-run` when it is not set.
    pub(crate) fn systemd_run(&self) -> Option<CommandLine> {
        self.command_line("HS_SYSTEMD_RUN", "systemd-run")
    }

    fn command_line(&self, setting: &str, standard: &str) -> Option<CommandLine> {
        let mut words = shlex_split(self.filled(setting).unwrap_or(standard))?.into_iter();
        let program = self.program(&words.next()?)?;
        Some(CommandLine {
            program,
            arguments: words.collect(),
        })
    }

    /// This program as a unit of systemd runs it: `HOBNIX_BIN` (the name the scripts use for it), else `hobnix` from the search
    /// path. Its absolute path is found here, once: the unit does not search for it.
    pub(crate) fn hobnix_program(&self) -> Option<Program> {
        self.program(self.filled("HOBNIX_BIN").unwrap_or("hobnix"))
    }

    /// The incus client: `HS_INCUS` if set and not empty, else `incus`. A name or a path, without arguments.
    pub(crate) fn incus_name(&self) -> &str {
        self.filled("HS_INCUS").unwrap_or("incus")
    }

    /// The journal reader: `HS_JOURNALCTL` if set and not empty, else `journalctl`. A name or a path, without arguments.
    pub(crate) fn journalctl_name(&self) -> &str {
        self.filled("HS_JOURNALCTL").unwrap_or("journalctl")
    }

    /// Where the passwords of a job unit are staged until systemd has copied them (ADR 0038 JR16): `HS_CREDENTIAL_DIR`, else a
    /// folder under `/run`, so that a restart ends them.
    pub(crate) fn credential_folder(&self) -> &str {
        self.filled("HS_CREDENTIAL_DIR")
            .unwrap_or(DEFAULT_CREDENTIAL_FOLDER)
    }

    /// Inside the unit of a job: the folder where systemd put the job's passwords, `CREDENTIALS_DIRECTORY` (a path, not a secret);
    /// None outside a unit or for a unit without passwords.
    pub fn credentials_directory(&self) -> Option<&std::path::Path> {
        self.variable("CREDENTIALS_DIRECTORY")
            .filter(|value| !value.is_empty())
            .map(std::path::Path::new)
    }

    /// The file of the machine's settings: `HS_MACHINE_FILE` if set and not empty, else `/etc/nixos/machine.toml`
    /// (`machine_file` of scripts/lib/machine.sh).
    pub(crate) fn machine_file(&self) -> PathBuf {
        PathBuf::from(
            self.filled("HS_MACHINE_FILE")
                .unwrap_or(DEFAULT_MACHINE_FILE),
        )
    }

    /// The folder of the process files: `HS_PROC_ROOT` if set and not empty, else `/proc` (a test knob of scripts/ssh-key.sh).
    pub(crate) fn proc_root(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_PROC_ROOT").unwrap_or(DEFAULT_PROC_ROOT))
    }

    /// The file with the seconds since boot: `HS_UPTIME_FILE`, else the one of the kernel.
    pub(crate) fn uptime_file(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_UPTIME_FILE").unwrap_or(DEFAULT_UPTIME_FILE))
    }

    /// Where the lock files are: `HS_LOCK`, `HS_LOCK_ADMIN` and `HS_ILOCK_DIR` if set and not empty, else those of the scripts.
    pub fn lock_paths(&self) -> LockPaths {
        let path = |name, default| PathBuf::from(self.filled(name).unwrap_or(default));
        LockPaths {
            storage: path("HS_LOCK", DEFAULT_STORAGE_LOCK),
            storage_admin: path("HS_LOCK_ADMIN", DEFAULT_STORAGE_ADMIN),
            dir: path("HS_ILOCK_DIR", DEFAULT_LOCK_DIR),
        }
    }

    /// The folder of the job records: `HS_JOBS_DIR` if set and not empty, else the one of the scripts.
    pub fn jobs_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_JOBS_DIR").unwrap_or(DEFAULT_JOBS_FOLDER))
    }

    /// The poke socket of `hobnixd`: `HS_DAEMON_SOCKET` if set and not empty, else the one under its runtime folder.
    pub fn daemon_socket(&self) -> PathBuf {
        PathBuf::from(
            self.filled("HS_DAEMON_SOCKET")
                .unwrap_or(DEFAULT_DAEMON_SOCKET),
        )
    }

    /// Whether `hobnixd` follows the units for the live state (machine.toml `daemonUnitWatch`, #1341 step 3): `HS_DAEMON_UNIT_WATCH`
    /// is `1`. The unit of `hobnixd` sets it; otherwise the old watcher `hs-unit-watch` runs.
    pub fn daemon_unit_watch(&self) -> bool {
        self.filled("HS_DAEMON_UNIT_WATCH") == Some("1")
    }

    /// Whether `hobnixd` sends the push messages of the event log (machine.toml `daemonEventNotify`, #1341 step 4):
    /// `HS_DAEMON_EVENT_NOTIFY` is `1`. The unit of `hobnixd` sets it; the timer `hs-event-notify` runs only while the daemon is stopped.
    pub fn daemon_event_notify(&self) -> bool {
        self.filled("HS_DAEMON_EVENT_NOTIFY") == Some("1")
    }

    /// Whether `hobnixd` collects the live state (machine.toml `daemonLiveCollect`, #1341 step 5d): `HS_DAEMON_LIVE_COLLECT` is `1`. The unit
    /// of `hobnixd` sets it; otherwise the old collector `hs-live` runs.
    pub fn daemon_live_collect(&self) -> bool {
        self.filled("HS_DAEMON_LIVE_COLLECT") == Some("1")
    }

    /// Which unit marks which topics: `HS_UNIT_TOPICS`, else lib/unit-topics.tsv of the scripts folder; None without either.
    pub fn unit_topics_file(&self) -> Option<PathBuf> {
        self.filled("HS_UNIT_TOPICS")
            .map(PathBuf::from)
            .or_else(|| {
                self.scripts_folder()
                    .map(|folder| PathBuf::from(format!("{folder}/lib/unit-topics.tsv")))
            })
    }

    /// `HS_BUSCTL` split as [`Config::systemctl`] splits its setting, `busctl` when it is not set.
    pub(crate) fn busctl(&self) -> Option<CommandLine> {
        self.command_line("HS_BUSCTL", "busctl")
    }

    /// The notify socket systemd gave a unit of `Type=notify`: `NOTIFY_SOCKET`, None outside such a unit.
    pub fn notify_socket(&self) -> Option<&str> {
        self.filled("NOTIFY_SOCKET")
    }

    /// How often systemd wants to hear from this program: `WATCHDOG_USEC`, None when it is not set, not a number, zero, or meant for
    /// another process (`WATCHDOG_PID`).
    pub fn watchdog_interval(&self) -> Option<std::time::Duration> {
        let for_us = self
            .filled("WATCHDOG_PID")
            .is_none_or(|pid| pid.parse() == Ok(std::process::id()));
        let micros: u64 = self.filled("WATCHDOG_USEC")?.parse().ok()?;
        (for_us && micros > 0).then(|| std::time::Duration::from_micros(micros))
    }

    /// Those of `names` that are set, with their values, empty ones too.
    pub(crate) fn named<'a>(
        &'a self,
        names: impl IntoIterator<Item = &'static str> + 'a,
    ) -> impl Iterator<Item = (&'static str, &'a OsStr)> {
        names
            .into_iter()
            .filter_map(|name| self.variable(name).map(|value| (name, value)))
    }

    /// Every variable whose name is UTF-8, with its value: for the one program that runs with the whole environment (`hs sys`).
    pub(crate) fn all_text_names(&self) -> impl Iterator<Item = (&str, &OsStr)> {
        self.variables
            .iter()
            .filter_map(|(name, value)| Some((name.to_str()?, value.as_os_str())))
    }

    /// A variable that is set, not empty and UTF-8.
    pub(crate) fn filled(&self, name: &str) -> Option<&str> {
        self.text(name).filter(|value| !value.is_empty())
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.variable(name).and_then(OsStr::to_str)
    }

    fn variable(&self, name: &str) -> Option<&OsStr> {
        self.variables
            .get(OsStr::new(name))
            .map(OsString::as_os_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(variables: &[(&str, &str)]) -> Config {
        Config::from_variables(variables.iter().copied())
    }

    #[test]
    fn the_log_level_comes_from_the_environment() {
        assert_eq!(config(&[]).log_level(), Level::Info);
        assert_eq!(config(&[("HOBNIX_LOG", "debug")]).log_level(), Level::Debug);
        assert_eq!(config(&[("HOBNIX_LOG", "loud")]).log_level(), Level::Info);
    }

    #[test]
    fn the_codes_are_under_run_unless_another_file_is_named() {
        let standard = PathBuf::from("/run/hs/remote-codes.json");
        assert_eq!(config(&[]).remote_codes_path(), standard);
        assert_eq!(
            config(&[("HS_REMOTE_CODES", "")]).remote_codes_path(),
            standard
        );
        assert_eq!(
            config(&[("HS_REMOTE_CODES", "/tmp/c")]).remote_codes_path(),
            PathBuf::from("/tmp/c")
        );
    }

    #[test]
    fn the_token_file_is_named_by_the_file_or_the_state_folder() {
        assert_eq!(
            config(&[]).token_file_path(),
            PathBuf::from("/var/lib/hs/api-tokens.json")
        );
        assert_eq!(
            config(&[("HS_STATE_DIR", "/tmp/s")]).token_file_path(),
            PathBuf::from("/tmp/s/api-tokens.json")
        );
        assert_eq!(
            config(&[("HS_STATE_DIR", "/tmp/s"), ("HS_TOKEN_FILE", "/tmp/t.json")])
                .token_file_path(),
            PathBuf::from("/tmp/t.json")
        );
    }

    #[test]
    fn the_locks_are_those_of_the_scripts_unless_others_are_named() {
        let standard = config(&[("HS_LOCK", "")]).lock_paths();
        assert_eq!(standard.storage, PathBuf::from("/run/hs-bulk.lock"));
        assert_eq!(standard.storage_admin, PathBuf::from("/run/hs-bulk.admin"));
        assert_eq!(standard.dir, PathBuf::from("/run/hs/lock"));
        let named = config(&[
            ("HS_LOCK", "/t/l"),
            ("HS_LOCK_ADMIN", "/t/a"),
            ("HS_ILOCK_DIR", "/t/d"),
        ])
        .lock_paths();
        assert_eq!(named.storage, PathBuf::from("/t/l"));
        assert_eq!(named.storage_admin, PathBuf::from("/t/a"));
        assert_eq!(named.dir, PathBuf::from("/t/d"));
    }

    #[test]
    fn the_password_folders_are_named_by_their_variables() {
        assert_eq!(config(&[]).credential_folder(), "/run/hs/credentials");
        let named = config(&[("HS_CREDENTIAL_DIR", "/tmp/c")]);
        assert_eq!(named.credential_folder(), "/tmp/c");
        assert_eq!(config(&[]).credentials_directory(), None);
        assert_eq!(
            config(&[("CREDENTIALS_DIRECTORY", "")]).credentials_directory(),
            None
        );
        let unit = config(&[("CREDENTIALS_DIRECTORY", "/run/credentials/u")]);
        assert_eq!(
            unit.credentials_directory(),
            Some(std::path::Path::new("/run/credentials/u"))
        );
    }

    #[test]
    fn the_jobs_and_the_daemon_socket_are_in_their_places_unless_others_are_named() {
        let standard = config(&[("HS_JOBS_DIR", "")]);
        assert_eq!(standard.jobs_folder(), PathBuf::from("/var/lib/hs/jobs"));
        assert_eq!(
            standard.daemon_socket(),
            PathBuf::from("/run/hobnixd/poke.sock")
        );
        let named = config(&[("HS_JOBS_DIR", "/t/j"), ("HS_DAEMON_SOCKET", "/t/p")]);
        assert_eq!(named.jobs_folder(), PathBuf::from("/t/j"));
        assert_eq!(named.daemon_socket(), PathBuf::from("/t/p"));
    }

    #[test]
    fn the_watchdog_is_on_only_for_this_process_and_a_time() {
        let ours = std::process::id().to_string();
        assert_eq!(config(&[]).watchdog_interval(), None);
        assert_eq!(config(&[]).notify_socket(), None);
        let unit = config(&[
            ("NOTIFY_SOCKET", "@/org/freedesktop/systemd1/notify"),
            ("WATCHDOG_USEC", "60000000"),
            ("WATCHDOG_PID", &ours),
        ]);
        assert_eq!(
            unit.notify_socket(),
            Some("@/org/freedesktop/systemd1/notify")
        );
        assert_eq!(
            unit.watchdog_interval(),
            Some(std::time::Duration::from_mins(1))
        );
        for bad in [
            [("WATCHDOG_USEC", "0"), ("WATCHDOG_PID", "")],
            [("WATCHDOG_USEC", "soon"), ("WATCHDOG_PID", "")],
            [("WATCHDOG_USEC", "60000000"), ("WATCHDOG_PID", "1")],
        ] {
            assert_eq!(config(&bad).watchdog_interval(), None, "{bad:?}");
        }
    }

    #[test]
    fn systemctl_may_be_a_command_with_arguments() {
        let command = config(&[("HS_SYSTEMCTL", "/bin/fake -q 'a b'")])
            .systemctl()
            .expect("a command");
        assert_eq!(command.program.path(), std::path::Path::new("/bin/fake"));
        assert_eq!(command.arguments, ["-q", "a b"]);
        for bad in ["'open", "  ", "no-such-program-here"] {
            assert!(
                config(&[("HS_SYSTEMCTL", bad)]).systemctl().is_none(),
                "{bad}"
            );
        }
    }

    #[test]
    fn systemd_run_may_be_a_command_with_arguments() {
        let command = config(&[("HS_SYSTEMD_RUN", "/bin/fake --user 'a b'")])
            .systemd_run()
            .expect("a command");
        assert_eq!(command.program.path(), std::path::Path::new("/bin/fake"));
        assert_eq!(command.arguments, ["--user", "a b"]);
        for bad in ["'open", "  ", "no-such-program-here"] {
            assert!(
                config(&[("HS_SYSTEMD_RUN", bad)]).systemd_run().is_none(),
                "{bad}"
            );
        }
        let none = config(&[("PATH", "/nonexistent")]);
        assert!(none.systemd_run().is_none());
    }

    #[test]
    fn hobnix_is_the_named_program_or_found_on_the_search_path() {
        let named = config(&[("HOBNIX_BIN", "/opt/hobnix/bin/hobnix")])
            .hobnix_program()
            .expect("a program");
        assert_eq!(named.path(), std::path::Path::new("/opt/hobnix/bin/hobnix"));
        let unset = config(&[("PATH", "/nonexistent"), ("HOBNIX_BIN", "")]);
        assert!(unset.hobnix_program().is_none());
    }

    #[test]
    fn the_scripts_are_in_their_folder_unless_another_one_is_named() {
        let folder = config(&[
            ("HS_SCRIPTS", "/s"),
            ("HS_VAULT", "/v.sh"),
            ("HS_REMOTE", ""),
        ]);
        assert!(folder.require_scripts().is_ok());
        assert_eq!(folder.vault_script().as_deref(), Some("/v.sh"));
        assert_eq!(folder.secrets_script().as_deref(), Some("/s/secrets.sh"));
        assert_eq!(folder.remote_script().as_deref(), Some("/s/remote.sh"));
        for unset in [config(&[]), config(&[("HS_SCRIPTS", "")])] {
            let error = unset.require_scripts().expect_err("no folder");
            assert!(matches!(error, Error::Missing(_)), "{error:?}");
            assert_eq!(error.message(), "HS_SCRIPTS is not set (run it through hs)");
        }
    }

    #[test]
    fn only_the_named_variables_are_handed_on() {
        let config = config(&[("HOME", "/root"), ("TZ", ""), ("OTHER", "x")]);
        let named: Vec<_> = config.named(["HOME", "TZ", "TMPDIR"]).collect();
        assert_eq!(
            named,
            [("HOME", OsStr::new("/root")), ("TZ", OsStr::new(""))]
        );
    }

    #[test]
    fn debug_shows_no_value() {
        let text = format!("{:?}", config(&[("HS_TOKEN", "hunter2")]));
        assert!(text.contains("HS_TOKEN"));
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn the_live_collector_is_the_daemons_only_when_the_unit_says_one() {
        let on = |value| {
            Config::from_variables([("HS_DAEMON_LIVE_COLLECT", value)]).daemon_live_collect()
        };
        assert!(on("1"));
        assert!(!on("0") && !on("") && !on("true"));
        assert!(!Config::from_variables([("PATH", "/bin")]).daemon_live_collect());
    }
}
