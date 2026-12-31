//! The questions of the capacity check, asked of the programs that know (ADR 0036 SA1, SA9): the readings in `state.db` through
//! `state.sh usage`, the maths of the forecast, `lsblk` and `smartctl` for the SSDs, `find` for the upload cache, and the one cache file of
//! the SSD wear.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
use crate::forecast;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::Duration;

/// What the check does with its numbers: the knobs of `scripts/lib/capacity.sh`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapacityKnobs {
    /// `HS_CAP_WARN_DAYS`: a forecast below this many days is reported.
    pub warn_days: i64,
    /// `HS_CAP_MIN_FILL`: a volume emptier than this percent is not forecast.
    pub min_fill: i64,
    /// `HS_CAP_URGENT_DAYS`: below this many days the key is `:urgent`.
    pub urgent_days: i64,
    /// `HS_CAP_MIN_DAYS`: the readings must span this many days.
    pub min_days: i64,
    /// `HS_CAP_MIN_SAMPLES`: and be at least this many.
    pub min_samples: i64,
    /// `HS_CAP_WEAR`: an SSD that has used this percent of its life is reported.
    pub wear: i64,
    /// `HS_CAP_WEAR_HIGH`: and at this percent urgently.
    pub wear_high: i64,
    /// `HS_CAP_CACHE_HOURS`: an upload that waited this many hours is reported.
    pub cache_hours: i64,
    /// `HS_CAP_CACHE`: another folder for the upload cache (it then counts as mounted).
    pub cache_folder: Option<String>,
    /// How long a reading of the wear is kept, in seconds.
    pub wear_ttl: i64,
    /// Whether `HS_SMARTCTL` names a `smartctl` (a test).
    pub is_smartctl_named: bool,
}

/// One reading of the wear of an SSD that is kept for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WearEntry {
    /// The device, `sda`.
    pub device: String,
    /// When it was read, seconds since 1970.
    pub read_at: i64,
    /// The text of the value: a percent or `-`.
    pub value: String,
}

/// The capacity check's questions.
pub trait CapacityProbe: fmt::Debug + Send + Sync {
    /// Read. The knobs.
    ///
    /// # Errors
    /// None today.
    fn knobs(&self) -> Result<CapacityKnobs, SystemError>;

    /// Read. All memory of the server and what is available now, in bytes (`MemTotal` and `MemAvailable` of `meminfo`); None when the file
    /// does not say both.
    ///
    /// # Errors
    /// None today.
    fn memory(&self) -> Result<Option<(u64, u64)>, SystemError>;

    /// Read. What `state.sh usage <volume> 30` prints (time, used and size per line); empty when it prints nothing.
    ///
    /// # Errors
    /// None today.
    fn usage_history(&self, volume: &str) -> Result<String, SystemError>;

    /// Read. What the forecast says to these words and this input ([`crate::forecast::answer`]); None for an unknown word. It is asked
    /// here so that a test can put its answer in.
    ///
    /// # Errors
    /// None today.
    fn forecast(&self, args: &[&str], input: &str) -> Result<Option<String>, SystemError>;

    /// Read. The SSDs: `lsblk -dno NAME,ROTA,TYPE` lines with rotation 0 and the type disk.
    ///
    /// # Errors
    /// None today.
    fn ssd_names(&self) -> Result<Vec<String>, SystemError>;

    /// Read. What `smartctl -A /dev/<device>` prints; None when it ends with another code than 0 or cannot run.
    ///
    /// # Errors
    /// None today.
    fn smart_attributes(&self, device: &str) -> Result<Option<String>, SystemError>;

    /// Read. The kept readings of the wear.
    ///
    /// # Errors
    /// None today.
    fn wear_cache(&self) -> Result<Vec<WearEntry>, SystemError>;

    /// Change. Keeps these readings of the wear for the next run (the cache file of the script; a failed write is not an error).
    ///
    /// # Errors
    /// None today.
    fn keep_wear(&self, entries: &[WearEntry]) -> Result<(), SystemError>;

    /// Read. Whether this process runs as root (`id -u` is 0).
    ///
    /// # Errors
    /// None today.
    fn is_root(&self) -> Result<bool, SystemError>;

    /// Read. When the oldest file of the folder was last changed, in whole seconds; None when there is none or `find` cannot run.
    ///
    /// # Errors
    /// None today.
    fn oldest_file_seconds(&self, folder: &str) -> Result<Option<i64>, SystemError>;

    /// Read. Whether the folder is a folder.
    ///
    /// # Errors
    /// None today.
    fn is_folder(&self, folder: &str) -> Result<bool, SystemError>;
}

/// The [`CapacityProbe`] of this machine.
#[derive(Debug)]
pub(crate) struct CapacityTools {
    knobs: CapacityKnobs,
    bash: Option<Program>,
    lsblk: Option<Program>,
    smartctl: Option<Program>,
    find: Option<Program>,
    state_script: Option<PathBuf>,
    wear_cache: PathBuf,
    meminfo: PathBuf,
    search_path: OsString,
}

const TIME_LIMIT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: usize = 1 << 20;

fn number(config: &Config, name: &str, standard: i64) -> i64 {
    config
        .filled(name)
        .and_then(|text| text.parse().ok())
        .unwrap_or(standard)
}

impl CapacityTools {
    pub(crate) fn new(config: &Config) -> CapacityTools {
        let is_smartctl_named = config.filled("HS_SMARTCTL").is_some();
        CapacityTools {
            meminfo: PathBuf::from(config.filled("HS_PROC").unwrap_or("/proc")).join("meminfo"),
            knobs: CapacityKnobs {
                warn_days: number(config, "HS_CAP_WARN_DAYS", 30),
                min_fill: number(config, "HS_CAP_MIN_FILL", 60),
                urgent_days: number(config, "HS_CAP_URGENT_DAYS", 7),
                min_days: number(config, "HS_CAP_MIN_DAYS", 3),
                min_samples: number(config, "HS_CAP_MIN_SAMPLES", 6),
                wear: number(config, "HS_CAP_WEAR", 80),
                wear_high: number(config, "HS_CAP_WEAR_HIGH", 95),
                cache_hours: number(config, "HS_CAP_CACHE_HOURS", 48),
                cache_folder: config.filled("HS_CAP_CACHE").map(str::to_string),
                wear_ttl: number(
                    config,
                    "HS_CAP_WEAR_TTL",
                    if is_smartctl_named { 0 } else { 3600 },
                ),
                is_smartctl_named,
            },
            bash: config.program("bash"),
            lsblk: config.program("lsblk"),
            smartctl: config.program(config.filled("HS_SMARTCTL").unwrap_or("smartctl")),
            find: config.program("find"),
            state_script: config.script_path("state.sh"),
            wear_cache: config.state_folder().join("wear-cache"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// What `program args` printed and its exit code; None when it cannot run. `input` is the text it reads (never a secret: the runner
    /// takes the text of a program's input this way only).
    fn run(
        &self,
        program: &Program,
        args: &[&str],
        input: Option<&str>,
    ) -> Option<(String, Option<i32>)> {
        let text = input.map(Secret::new);
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: text.as_ref().map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Capacity, "run", "capacity").ok()?;
        Some((
            String::from_utf8_lossy(&finished.stdout).into_owned(),
            finished.code,
        ))
    }
}

/// `MemTotal` and `MemAvailable`, which are given in KiB.
fn memory_of(meminfo: &str) -> Option<(u64, u64)> {
    let bytes = |key: &str| {
        meminfo
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                (words.next() == Some(key)).then(|| words.next())?
            })
            .next_back()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Some((bytes("MemTotal:")?, bytes("MemAvailable:")?))
}

impl CapacityProbe for CapacityTools {
    fn knobs(&self) -> Result<CapacityKnobs, SystemError> {
        Ok(self.knobs.clone())
    }

    fn memory(&self) -> Result<Option<(u64, u64)>, SystemError> {
        Ok(fs::read_to_string(&self.meminfo)
            .ok()
            .and_then(|text| memory_of(&text)))
    }

    fn usage_history(&self, volume: &str) -> Result<String, SystemError> {
        let (Some(bash), Some(script)) = (
            self.bash.as_ref(),
            self.state_script.as_ref().and_then(|path| path.to_str()),
        ) else {
            return Ok(String::new());
        };
        Ok(self
            .run(bash, &[script, "usage", volume, "30"], None)
            .map(|(text, _)| text)
            .unwrap_or_default())
    }

    fn forecast(&self, args: &[&str], input: &str) -> Result<Option<String>, SystemError> {
        Ok(forecast::answer(args, input))
    }

    fn ssd_names(&self) -> Result<Vec<String>, SystemError> {
        let Some(lsblk) = self.lsblk.as_ref() else {
            return Ok(Vec::new());
        };
        let text = self
            .run(lsblk, &["-dno", "NAME,ROTA,TYPE"], None)
            .map(|(text, _)| text)
            .unwrap_or_default();
        Ok(text
            .split('\n')
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let (name, rotation, kind) = (words.next()?, words.next()?, words.next()?);
                (rotation == "0" && kind == "disk").then(|| name.to_string())
            })
            .collect())
    }

    fn smart_attributes(&self, device: &str) -> Result<Option<String>, SystemError> {
        let Some(smartctl) = self.smartctl.as_ref() else {
            return Ok(None);
        };
        let path = format!("/dev/{device}");
        Ok(self
            .run(smartctl, &["-A", &path], None)
            .filter(|(_, code)| *code == Some(0))
            .map(|(text, _)| text))
    }

    fn wear_cache(&self) -> Result<Vec<WearEntry>, SystemError> {
        let Ok(bytes) = fs::read(&self.wear_cache) else {
            return Ok(Vec::new());
        };
        let text = String::from_utf8_lossy(&bytes);
        Ok(text
            .split('\n')
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let (device, read_at, value) = (
                    fields.next()?,
                    fields.next()?,
                    fields.next().unwrap_or_default(),
                );
                // `[[ "$cts" =~ ^[0-9]+$ ]] || continue`
                (!read_at.is_empty() && read_at.chars().all(|digit| digit.is_ascii_digit())).then(
                    || WearEntry {
                        device: device.to_string(),
                        read_at: read_at.parse().unwrap_or(0),
                        value: value.to_string(),
                    },
                )
            })
            .collect())
    }

    fn keep_wear(&self, entries: &[WearEntry]) -> Result<(), SystemError> {
        let mut text = String::new();
        for entry in entries {
            for word in [
                entry.device.as_str(),
                "\t",
                &entry.read_at.to_string(),
                "\t",
                entry.value.as_str(),
                "\n",
            ] {
                text.push_str(word);
            }
        }
        let mut temporary = self.wear_cache.clone().into_os_string();
        temporary.push(".new");
        let temporary = PathBuf::from(temporary);
        // a failed write is ignored: a check never fails because of its cache
        if fs::write(&temporary, text).is_ok() && fs::rename(&temporary, &self.wear_cache).is_err()
        {
            fs::remove_file(&temporary).unwrap_or_default();
        }
        Ok(())
    }

    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(fs::metadata("/proc/self").is_ok_and(|meta| meta.uid() == 0))
    }

    fn oldest_file_seconds(&self, folder: &str) -> Result<Option<i64>, SystemError> {
        let Some(find) = self.find.as_ref() else {
            return Ok(None);
        };
        let text = self
            .run(find, &[folder, "-type", "f", "-printf", "%T@\\n"], None)
            .map(|(text, _)| text)
            .unwrap_or_default();
        // `sort -n | head -n1 | cut -d. -f1`: the smallest time, its whole seconds
        let oldest = text
            .split('\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| {
                let (whole, fraction) = line.split_once('.').unwrap_or((line, ""));
                Some((whole.parse::<i64>().ok()?, fraction.to_string()))
            })
            .min();
        Ok(oldest.map(|(whole, _)| whole))
    }

    fn is_folder(&self, folder: &str) -> Result<bool, SystemError> {
        Ok(fs::metadata(folder).is_ok_and(|meta| meta.is_dir()))
    }
}
