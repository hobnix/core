//! The processor and the sensors of the board, read only (ADR 0036 SA1): the text of `/proc/cpuinfo` and the folders of
//! `/sys/class/hwmon`, as scripts/hardware.sh reads them. No program is started.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_CPUINFO: &str = "/proc/cpuinfo";
const DEFAULT_HWMON: &str = "/sys/class/hwmon";
/// A sensor file holds a number: a longer file is not read further.
const FILE_LIMIT: usize = 4096;
/// The text of `/proc/cpuinfo` is some kilobytes for each processor; a file larger than this is not read.
const CPUINFO_LIMIT: u64 = 16 << 20;

/// What a sensor file measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingKind {
    /// `temp<N>_input`, in thousandths of a degree.
    Temperature,
    /// `fan<N>_input`, in turns per minute.
    Fan,
}

/// One `temp<N>_input` or `fan<N>_input` file of a chip that could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// Temperature or fan.
    pub kind: ReadingKind,
    /// The file name without `_input`: `temp1`, `fan2`.
    pub id: String,
    /// The content of the file without its trailing newlines (what `$(cat file)` gives).
    pub value: String,
    /// The content of `<id>_label`, empty when there is none.
    pub label: String,
}

/// One folder `hwmon*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    /// The content of the file `name`, empty when it cannot be read.
    pub name: String,
    /// The temperatures in the order of their file names, then the fans in theirs.
    pub readings: Vec<Reading>,
}

/// The processor and the sensors.
pub trait Sensors: fmt::Debug + Send + Sync {
    /// Read. The text of `/proc/cpuinfo`; None when it cannot be read.
    ///
    /// # Errors
    /// None today.
    fn cpu_info(&self) -> Result<Option<String>, SystemError>;

    /// Read. The chips in the order of the folder names; a folder or a file that cannot be read is left out.
    ///
    /// # Errors
    /// None today.
    fn chips(&self) -> Result<Vec<Chip>, SystemError>;
}

/// The [`Sensors`] of this machine.
#[derive(Debug)]
pub(crate) struct SensorFiles {
    cpu_info: PathBuf,
    hwmon: PathBuf,
}

impl SensorFiles {
    /// `HS_CPUINFO` and `HS_HWMON_DIR` name other places (the tests of the script use them).
    pub(crate) fn new(config: &Config) -> SensorFiles {
        SensorFiles {
            cpu_info: PathBuf::from(config.filled("HS_CPUINFO").unwrap_or(DEFAULT_CPUINFO)),
            hwmon: PathBuf::from(config.filled("HS_HWMON_DIR").unwrap_or(DEFAULT_HWMON)),
        }
    }
}

impl Sensors for SensorFiles {
    fn cpu_info(&self) -> Result<Option<String>, SystemError> {
        let Ok(file) = fs::File::open(&self.cpu_info) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let read =
            std::io::Read::read_to_end(&mut std::io::Read::take(file, CPUINFO_LIMIT), &mut bytes);
        Ok(read
            .ok()
            .map(|_| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn chips(&self) -> Result<Vec<Chip>, SystemError> {
        let Ok(entries) = fs::read_dir(&self.hwmon) else {
            return Ok(Vec::new());
        };
        let mut folders: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"hwmon"))
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        folders.sort();
        Ok(folders.iter().map(|folder| chip_of(folder)).collect())
    }
}

fn chip_of(folder: &Path) -> Chip {
    let mut readings = readings_of(folder, "temp", ReadingKind::Temperature);
    readings.extend(readings_of(folder, "fan", ReadingKind::Fan));
    Chip {
        name: file_text(&folder.join("name")).unwrap_or_default(),
        readings,
    }
}

/// The files `<prefix><digit>*_input` of the folder, in the order of their names, that can be read.
fn readings_of(folder: &Path, prefix: &str, kind: ReadingKind) -> Vec<Reading> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    // the glob sorts the whole file names, `temp10_input` before `temp1_input` as bytes
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| input_id(name, prefix).is_some())
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|name| input_id(name, prefix))
        .filter_map(|id| {
            let value = file_text(&folder.join(format!("{id}_input")))?;
            let label = file_text(&folder.join(format!("{id}_label"))).unwrap_or_default();
            Some(Reading {
                kind,
                id,
                value,
                label,
            })
        })
        .collect()
}

/// `temp1` for `temp1_input`: the glob `temp[0-9]*_input`.
fn input_id(name: &str, prefix: &str) -> Option<String> {
    let id = name.strip_suffix("_input")?;
    let rest = id.strip_prefix(prefix)?;
    rest.chars()
        .next()
        .is_some_and(|first| first.is_ascii_digit())
        .then(|| id.to_string())
}

/// The text of a small file without trailing newlines; None when it cannot be read.
fn file_text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let limited = bytes.get(..FILE_LIMIT).unwrap_or(&bytes);
    let text = String::from_utf8_lossy(limited);
    Some(text.trim_end_matches('\n').to_string())
}

#[cfg(test)]
mod tests;
