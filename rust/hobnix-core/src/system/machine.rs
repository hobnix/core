//! The settings file of the machine (`machine.toml`) and what the SSH keys in it need: the fingerprint of a key (`ssh-keygen`) and the
//! key this session logged in with (the environment of the process and its parents, and the log of `sshd`). It is what
//! scripts/ssh-key.sh does for `--list`.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use self::ssh::{KeyFile, connection_in, fingerprint_in_log, fingerprint_of, parent_of};

/// A read has a time limit; the shell it replaces had none, a hung tool must not hang the list.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// What of an answer is kept: `journalctl -n 5000` is a few hundred kilobytes.
const OUTPUT_LIMIT: usize = 8 << 20;
/// The lines of the log `journalctl` is asked for.
const LOG_LINES: &str = "5000";
/// The key that holds the list of SSH keys.
const SSH_KEYS: &str = "sshKeys";

/// The machine's settings and the login of this session.
pub trait Machine: fmt::Debug + Send + Sync {
    /// Read. The lines of `sshKeys` in `machine.toml`, in the order of the file; None when the file has no such list.
    ///
    /// # Errors
    /// `NotFound` when the file cannot be read, `Unparsable` when it is not TOML or `sshKeys` is not a list of texts.
    fn ssh_keys(&self) -> Result<Option<Vec<String>>, SystemError>;

    /// Read. The fingerprint (`SHA256:...`) `ssh-keygen -l` gives for the key line; None when there is no `ssh-keygen` or it does
    /// not accept the line.
    ///
    /// # Errors
    /// `TimedOut`; `NotFound` when no temporary file can be made.
    fn fingerprint(&self, key_line: &str) -> Result<Option<String>, SystemError>;

    /// Read. The fingerprint of the key this SSH session logged in with: `HS_SSH_CURRENT_FP` when it is set, else found from
    /// `SSH_CONNECTION` (of this process or the nearest parent that has it) in the log of `sshd`. None when it cannot be told.
    ///
    /// # Errors
    /// `TimedOut` when `journalctl` takes too long.
    fn session_fingerprint(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of `machine.toml`; None when the file is not there, cannot be read or is not UTF-8 (the shell tests `-r` and Python
    /// refuses the bytes the same way).
    ///
    /// # Errors
    /// None today; the answer is the text or its absence.
    fn current_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of the copy `hs rebuild` keeps after a good switch (`machine.toml.built`), None as [`Machine::current_text`].
    ///
    /// # Errors
    /// None today.
    fn built_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of `machine.toml.example`, the layout of the file (`machine_example` of scripts/lib/machine.sh): the one of the setup,
    /// or the one the installed capability packages extend when that starts with it. None when there is none or it is no text.
    ///
    /// # Errors
    /// None today.
    fn example_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of `config/items.gen.json`, the options of the schema as the generator writes them; None when no file is there.
    ///
    /// # Errors
    /// None today.
    fn items_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of `schema.overlay.json`, the options of the installed capability packages; None when it is not there.
    ///
    /// # Errors
    /// None today.
    fn overlay_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. One value of the stamp of the last rebuild, `last-rebuild-rev` in the state folder: the text after `key=` of the first line that
    /// starts so (`stamp_get` of scripts/lib/stamp.sh); None when there is no such line or no file.
    ///
    /// # Errors
    /// None today.
    fn rebuild_stamp(&self, key: &str) -> Result<Option<String>, SystemError>;

    /// Read. The seconds the last good rebuild took, as the file `last-rebuild-seconds` holds them; None when it is not there. The text is
    /// not checked: `rebuild_took` of scripts/lib/effect.sh falls back to its placeholder for anything but digits.
    ///
    /// # Errors
    /// None today.
    fn rebuild_seconds(&self) -> Result<Option<String>, SystemError>;

    /// Read. The name of the admin account: the first line of its file, `adminuser` when the file is missing or its first line is empty
    /// (`admin_user` of scripts/lib/admin.sh).
    ///
    /// # Errors
    /// None today.
    fn admin_user(&self) -> Result<String, SystemError>;

    /// Read. The text of the file Nix writes `siteName` to (`cat`: without the line ends at its end); None when it cannot be read.
    ///
    /// # Errors
    /// None today.
    fn site_name_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Whether `name` is a time zone: a file of that name in the zone folder (`hs config set timeZone`). A name with a `..`, or that
    /// starts with `/`, is none.
    ///
    /// # Errors
    /// None today.
    fn time_zone_exists(&self, name: &str) -> Result<bool, SystemError>;

    /// Change. Sets `key` to the TOML value `raw` in `machine.toml`, as `machine_set` does: the line of the option changes (or is added), the
    /// comments stay, the file as it was is copied to `machine.toml.before-<tag>` in the state folder, and the file is replaced whole.
    /// The caller holds the lock of the file (ADR 0046 C2).
    ///
    /// # Errors
    /// `NotFound` when the file cannot be read, `Unparsable` when it is not UTF-8, `Refused` when the key or the value is wrong, the file or
    /// the result does not parse, or it cannot be written.
    fn set_value(&self, key: &str, raw: &str, tag: &str) -> Result<(), SystemError>;

    /// Change. Puts `text`, what `machine.toml` held before a change, back over it, with the mode and owner of the file as they are now. No
    /// copy is made. The caller holds the lock of the file.
    ///
    /// # Errors
    /// `Refused` when the file cannot be written.
    fn put_back(&self, text: &str) -> Result<(), SystemError>;

    /// Change. Writes `text`, what `machine.toml` held before a change of several options, as `machine.toml.before-<tag>` in the state folder,
    /// with the mode of the file (`cp -p`). It replaces the copies the single changes made.
    ///
    /// # Errors
    /// `Refused` when the tag is not one word or the copy cannot be written.
    fn keep_copy(&self, tag: &str, text: &str) -> Result<(), SystemError>;

    /// Change. Replaces the file by `text` (a sync of the layout): the file as it was is copied to `machine.toml.before-<tag>`, the new text is
    /// written whole beside it and renamed over it, with the mode and the owner of the old file. The caller holds the lock of the file.
    ///
    /// # Errors
    /// `NotFound` when the file cannot be read, `Refused` when the tag is not one word or the file cannot be written.
    fn replace_file(&self, tag: &str, text: &str) -> Result<(), SystemError>;

    /// Change. Comments the line of `key` out, as `machine_unset` does; nothing changes (no copy either) when the file has no such option.
    ///
    /// # Errors
    /// As [`Machine::set_value`].
    fn unset_value(&self, key: &str, tag: &str) -> Result<(), SystemError>;
}

/// The [`Machine`] of this machine.
#[derive(Debug)]
pub(crate) struct MachineTool {
    file: PathBuf,
    built_file: PathBuf,
    items_files: Vec<PathBuf>,
    overlay_file: PathBuf,
    stamp_file: PathBuf,
    seconds_file: PathBuf,
    admin_user_file: PathBuf,
    site_name_file: PathBuf,
    zoneinfo: Vec<PathBuf>,
    proc_root: PathBuf,
    search_path: OsString,
    /// `HS_SSH_CURRENT_FP`, which stands in for the detected key.
    session_override: Option<String>,
    /// `SSH_CONNECTION` of this process.
    connection: Option<String>,
    ssh_keygen: Option<Program>,
    journalctl: Option<Program>,
    places: write::Places,
    example: (Option<PathBuf>, Option<PathBuf>, PathBuf),
    generated: PathBuf,
}

impl MachineTool {
    pub(crate) fn new(config: &Config) -> MachineTool {
        MachineTool {
            file: config.machine_file(),
            built_file: config.machine_built_file(),
            items_files: config.items_files(),
            overlay_file: config.schema_overlay_file(),
            stamp_file: config.rebuild_stamp_file(),
            seconds_file: config.rebuild_seconds_file(),
            admin_user_file: config.admin_user_file(),
            site_name_file: config.site_name_file(),
            zoneinfo: config.zoneinfo_folders(),
            proc_root: config.proc_root(),
            search_path: config.search_path().to_os_string(),
            session_override: config.filled("HS_SSH_CURRENT_FP").map(str::to_string),
            connection: config.filled("SSH_CONNECTION").map(str::to_string),
            ssh_keygen: config.program("ssh-keygen"),
            journalctl: config.program("journalctl"),
            example: config.machine_example_files(),
            generated: config.generated_folder(),
            places: write::Places {
                file: config.machine_file(),
                state: config.state_folder(),
                cache: config.machine_cache_dir(),
            },
        }
    }

    fn file_error(&self, action: &'static str, kind: SystemErrorKind) -> SystemError {
        SystemError::new(
            SystemName::Machine,
            action,
            self.file.display().to_string(),
            kind,
        )
    }

    /// The `SSH_CONNECTION` of this process or of the nearest parent that has one, as scripts/ssh-key.sh finds it (sudo drops the
    /// variable, and root can read the environment of a parent).
    fn connection(&self) -> Option<String> {
        if self.connection.is_some() {
            return self.connection.clone();
        }
        let mut pid = std::process::id();
        while pid > 1 {
            let environment = fs::read(self.proc_root.join(pid.to_string()).join("environ"));
            if let Some(found) = environment.ok().and_then(|bytes| connection_in(&bytes)) {
                return Some(found);
            }
            let stat = fs::read_to_string(self.proc_root.join(pid.to_string()).join("stat"));
            pid = stat.ok().and_then(|text| parent_of(&text)).unwrap_or(0);
        }
        None
    }

    /// Runs `program` and gives its output when it ends with success, None when it does not.
    fn answer(
        &self,
        program: &Program,
        action: &'static str,
        args: &[&str],
    ) -> Result<Option<Vec<u8>>, SystemError> {
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::KeptErrors,
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Machine, action, "ssh keys")?;
        Ok((finished.code == Some(0)).then_some(finished.stdout))
    }
}

impl Machine for MachineTool {
    fn current_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.file).ok())
    }

    fn built_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.built_file).ok())
    }

    fn items_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self
            .items_files
            .iter()
            .find(|file| file.is_file())
            .and_then(|file| fs::read_to_string(file).ok()))
    }

    fn overlay_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.overlay_file).ok())
    }

    fn example_text(&self) -> Result<Option<String>, SystemError> {
        Ok(files::example_text(&self.example, &self.generated))
    }

    fn replace_file(&self, tag: &str, text: &str) -> Result<(), SystemError> {
        write::change(&self.places, tag, |_| Ok(Some(text.to_string())))
    }

    fn rebuild_seconds(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.seconds_file).ok())
    }

    fn admin_user(&self) -> Result<String, SystemError> {
        Ok(files::admin_user(&self.admin_user_file))
    }

    fn site_name_text(&self) -> Result<Option<String>, SystemError> {
        Ok(files::site_name_text(&self.site_name_file))
    }

    fn time_zone_exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(files::time_zone_exists(&self.zoneinfo, name))
    }

    fn set_value(&self, key: &str, raw: &str, tag: &str) -> Result<(), SystemError> {
        write::change(&self.places, tag, |text| {
            edit::set_text(text, key, raw).map(Some)
        })
    }

    fn keep_copy(&self, tag: &str, text: &str) -> Result<(), SystemError> {
        write::keep_copy(&self.places, tag, text)
    }

    fn put_back(&self, text: &str) -> Result<(), SystemError> {
        write::put_back(&self.places, text)
    }

    fn unset_value(&self, key: &str, tag: &str) -> Result<(), SystemError> {
        write::change(&self.places, tag, |text| edit::unset_text(text, key))
    }

    fn rebuild_stamp(&self, key: &str) -> Result<Option<String>, SystemError> {
        let prefix = format!("{key}=");
        Ok(fs::read_to_string(&self.stamp_file).ok().and_then(|text| {
            text.split('\n')
                .find_map(|line| line.strip_prefix(prefix.as_str()))
                .map(str::to_string)
        }))
    }

    fn ssh_keys(&self) -> Result<Option<Vec<String>>, SystemError> {
        let text = fs::read_to_string(&self.file).map_err(|error| {
            self.file_error("read", SystemErrorKind::NotFound)
                .because(error)
        })?;
        let table: toml::Table = text.parse().map_err(|error| {
            self.file_error("read", SystemErrorKind::Unparsable)
                .because(error)
        })?;
        let Some(value) = table.get(SSH_KEYS) else {
            return Ok(None);
        };
        let unreadable = || {
            self.file_error("read", SystemErrorKind::Unparsable)
                .with_detail("sshKeys is not a list of texts")
        };
        let list = value.as_array().ok_or_else(unreadable)?;
        list.iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<String>>>()
            .map(Some)
            .ok_or_else(unreadable)
    }

    fn fingerprint(&self, key_line: &str) -> Result<Option<String>, SystemError> {
        let Some(program) = &self.ssh_keygen else {
            return Ok(None);
        };
        let file = KeyFile::with(key_line).map_err(|error| {
            self.file_error("write a key to", SystemErrorKind::NotFound)
                .because(error)
        })?;
        let path = file.path().to_string_lossy().into_owned();
        let listing = self.answer(program, "fingerprint", &["-lf", &path])?;
        Ok(listing.and_then(|bytes| fingerprint_of(&String::from_utf8_lossy(&bytes))))
    }

    fn session_fingerprint(&self) -> Result<Option<String>, SystemError> {
        if let Some(fingerprint) = &self.session_override {
            return Ok(Some(fingerprint.clone()));
        }
        let Some(connection) = self.connection() else {
            return Ok(None);
        };
        let Some(program) = &self.journalctl else {
            return Ok(None);
        };
        let mut words = connection.split_whitespace();
        let (Some(ip), Some(port)) = (words.next(), words.next()) else {
            return Ok(None);
        };
        let args = [
            "-u",
            "sshd.service",
            "-u",
            "ssh.service",
            "--no-pager",
            "-o",
            "cat",
            "-n",
            LOG_LINES,
        ];
        let log = self.answer(program, "read the log of sshd", &args)?;
        Ok(log.and_then(|bytes| fingerprint_in_log(&String::from_utf8_lossy(&bytes), ip, port)))
    }
}

pub(crate) mod edit;
mod files;
mod ssh;
#[cfg(test)]
mod tests;
mod write;
#[cfg(test)]
mod write_tests;
