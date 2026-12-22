//! What the plan of an admin chore reads from this server (scripts/admin-change.sh): whether a push address is set, which layout the bulk
//! storage has, whether the upload cache is mounted, whether a fan controller is there. Nothing is changed.

use super::config::Config;
use super::error::SystemName;
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIME_LIMIT: Duration = Duration::from_secs(10);
const DEFAULT_CACHE: &str = "/mnt/bulk/cache";
const DEFAULT_BULK_TYPE: &str = "/etc/hs/bulk-type";
const DEFAULT_HWMON: &str = "/sys/class/hwmon";
const DEFAULT_ETC: &str = "/etc/hs";

/// The facts the plans of the admin chores need.
pub trait Admin: fmt::Debug + Send + Sync {
    /// Read. Whether a push address is set: the file `HS_NOTIFY_FILE` (else `notify-url` in the state folder) is not empty, or the setting
    /// `notifyUrl` has a first line (its file, else the legacy file of `/etc/hs`).
    fn has_push_address(&self) -> bool;

    /// Read. The layout of the bulk storage as the file `bulk-type` says it, `zfs` when there is none.
    fn bulk_type(&self) -> String;

    /// Read. Whether a disk is mounted on the upload cache (`mountpoint -q`).
    fn is_cache_mounted(&self) -> bool;

    /// Read. Whether a fan controller is there: a `pwm1` in one of the folders `hwmon*`.
    fn has_fan_controller(&self) -> bool;
}

/// The [`Admin`] of this machine.
#[derive(Debug)]
pub(crate) struct AdminFiles {
    notify_file: PathBuf,
    setting_file: PathBuf,
    legacy_file: PathBuf,
    bulk_type_file: PathBuf,
    cache_folder: String,
    hwmon_folder: PathBuf,
    mountpoint: Option<Program>,
    search_path: OsString,
}

impl AdminFiles {
    /// `HS_NOTIFY_FILE`, `HS_BULK_TYPE_FILE`, `HS_CACHE_DIR`, `HS_HWMON_DIR`, `HS_ETC_DIR` and `HS_MOUNTPOINT` are the test knobs of the script.
    pub(crate) fn new(config: &Config) -> AdminFiles {
        let setting_file = config.state_folder().join("notify-url");
        AdminFiles {
            notify_file: config
                .filled("HS_NOTIFY_FILE")
                .map_or_else(|| setting_file.clone(), PathBuf::from),
            setting_file,
            legacy_file: Path::new(config.filled("HS_ETC_DIR").unwrap_or(DEFAULT_ETC))
                .join("notify-url"),
            bulk_type_file: PathBuf::from(
                config
                    .filled("HS_BULK_TYPE_FILE")
                    .unwrap_or(DEFAULT_BULK_TYPE),
            ),
            cache_folder: config
                .filled("HS_CACHE_DIR")
                .unwrap_or(DEFAULT_CACHE)
                .to_string(),
            hwmon_folder: PathBuf::from(config.filled("HS_HWMON_DIR").unwrap_or(DEFAULT_HWMON)),
            mountpoint: config.program(config.filled("HS_MOUNTPOINT").unwrap_or("mountpoint")),
            search_path: config.search_path().to_os_string(),
        }
    }
}

/// `IFS= read -r line < file`: the first line, None when the file cannot be read.
fn first_line(file: &Path) -> Option<String> {
    let bytes = fs::read(file).ok()?;
    Some(
        String::from_utf8_lossy(&bytes)
            .split('\n')
            .next()
            .unwrap_or_default()
            .to_string(),
    )
}

impl Admin for AdminFiles {
    fn has_push_address(&self) -> bool {
        // `[ -s file ]`
        if fs::metadata(&self.notify_file).is_ok_and(|meta| meta.len() > 0) {
            return true;
        }
        // `setting_get notifyUrl`: the file of the setting when it can be read, else its legacy file
        let line = first_line(&self.setting_file).or_else(|| first_line(&self.legacy_file));
        line.is_some_and(|text| !text.is_empty())
    }

    fn bulk_type(&self) -> String {
        // `$(cat file 2>/dev/null || echo zfs)`: the whole text, without the line ends at its end
        match fs::read(&self.bulk_type_file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes)
                .trim_end_matches('\n')
                .to_string(),
            Err(_error) => "zfs".to_string(),
        }
    }

    fn is_cache_mounted(&self) -> bool {
        let Some(program) = self.mountpoint.as_ref() else {
            return false;
        };
        let args = ["-q", self.cache_folder.as_str()];
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: 1 << 10,
            run_as: None,
        };
        process::run(&call, SystemName::Admin, "run", "mountpoint")
            .is_ok_and(|finished| finished.code == Some(0))
    }

    fn has_fan_controller(&self) -> bool {
        let Ok(entries) = fs::read_dir(&self.hwmon_folder) else {
            return false;
        };
        entries
            .flatten()
            .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"hwmon"))
            .any(|entry| entry.path().join("pwm1").exists())
    }
}
