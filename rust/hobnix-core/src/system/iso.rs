//! The ISO library, read only (ADR 0036 SA1): the folder of install images, the small `<name>.iso.meta` file next to each image and the
//! instances that have an image attached (`scripts/lib/iso.sh`: `iso_dir`, `iso_meta`, `iso_names`, `iso_used_by`).

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::incus::INCUS_ENVIRONMENT;
use super::iso_probe::IsoProbe;
pub use super::iso_probe::SourceFile;
use super::parts::{PartFiles, Parts};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use serde_json::Value;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;
use std::time::Duration;

/// The folder when no setting names one.
const DEFAULT_DIR: &str = "/var/lib/hs/iso";
/// A meta file is a few lines; more than this is not read.
const META_LIMIT: u64 = 1 << 20;
/// `incus query` answers at once; a hung one is stopped after this.
const TIME_LIMIT: Duration = Duration::from_mins(1);
const OUTPUT_LIMIT: usize = 64 << 20;

/// One image of the library, as its folder and its meta file tell. A value is None when the meta file has no line of that key and
/// `Some("")` when the line is there and empty: scripts/iso.sh shows the two differently.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IsoImage {
    /// The file name, ending in `.iso`.
    pub name: String,
    /// The size of the file in bytes; 0 when it cannot be told.
    pub bytes: u64,
    /// `algo` of the meta file.
    pub algo: Option<String>,
    /// `hash` of the meta file.
    pub hash: Option<String>,
    /// `verified` of the meta file.
    pub verified: Option<String>,
    /// `source` of the meta file.
    pub source: Option<String>,
    /// `added` of the meta file.
    pub added: Option<String>,
    /// The instances that have the image attached, in the order Incus lists them.
    pub used_by: Vec<String>,
}

/// The ISO library.
pub trait Iso: fmt::Debug + Send + Sync {
    /// Read. The folder of the library: `HS_ISO_DIR`, else the setting `isoDir`, else `/var/lib/hs/iso`.
    ///
    /// # Errors
    /// None today.
    fn dir(&self) -> Result<PathBuf, SystemError>;

    /// Read. The images of the library by file name, each with its meta file and the instances that use it. A folder that is not there has
    /// none. Instances that cannot be asked (no Incus, no answer) use nothing.
    ///
    /// # Errors
    /// None today.
    fn images(&self) -> Result<Vec<IsoImage>, SystemError>;

    /// Read. Whether anything is in the library folder under this file name, a link that leads somewhere included (`-e`).
    ///
    /// # Errors
    /// None today.
    fn exists(&self, name: &str) -> Result<bool, SystemError>;

    /// Read. What the file at an absolute path is, as the plan of an add looks at it (`-f`, `-r`, `stat -c %s`).
    ///
    /// # Errors
    /// None today.
    fn source_file(&self, path: &str) -> Result<SourceFile, SystemError>;

    /// Read. The bytes free where the library is (`df -PB1`, on the folder or the nearest one above it that is there); None when `df` gives
    /// no number.
    ///
    /// # Errors
    /// None today.
    fn free_bytes(&self) -> Result<Option<u64>, SystemError>;

    /// Read. The size an http(s) server says an image has (`curl -sIL --max-time 8 --proto =http,https`, `HS_CURL` for the program); 0
    /// when it says none or does not answer. The one network request of a plan.
    ///
    /// # Errors
    /// None today.
    fn remote_size(&self, url: &str) -> Result<u64, SystemError>;

    /// Change. Deletes an image and its checksum record from the library folder: `rm -f -- DIR/NAME DIR/NAME.meta`. A link is removed, never
    /// followed; a name that is not one plain file name is refused before anything is touched.
    ///
    /// # Errors
    /// `Refused` for such a name, and when a file that is there could not be removed.
    fn remove_image(&self, name: &str) -> Result<(), SystemError>;
}

/// The [`Iso`] of this machine.
#[derive(Debug)]
pub(crate) struct IsoFolder {
    dir: Option<PathBuf>,
    parts: PartFiles,
    incus: Option<Program>,
    incus_name: String,
    search_path: OsString,
    environment: Vec<(&'static str, OsString)>,
    probe: IsoProbe,
}

impl IsoFolder {
    pub(crate) fn new(config: &Config) -> IsoFolder {
        let incus_name = config.incus_name().to_string();
        IsoFolder {
            dir: config.filled("HS_ISO_DIR").map(PathBuf::from),
            parts: PartFiles::new(config),
            incus: config.program(&incus_name),
            incus_name,
            search_path: config.search_path().to_os_string(),
            environment: config
                .named(INCUS_ENVIRONMENT)
                .map(|(name, value)| (name, value.to_os_string()))
                .collect(),
            probe: IsoProbe::new(config),
        }
    }

    /// The disk devices of all instances as (instance, source); empty when Incus cannot be asked or does not answer with a list.
    fn attached(&self) -> Vec<(String, String)> {
        let Some(program) = self.incus.as_ref() else {
            return Vec::new();
        };
        let environment: Vec<(&str, &std::ffi::OsStr)> = self
            .environment
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args: &["query", "/1.0/instances?recursion=2"],
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let Ok(finished) = process::run(&call, SystemName::Iso, "query", &self.incus_name) else {
            return Vec::new();
        };
        if finished.code != Some(0) || finished.is_stdout_cut {
            return Vec::new();
        }
        attached_in(&finished.stdout)
    }
}

/// The (instance, source) pairs of the disk devices in the answer of Incus.
fn attached_in(answer: &[u8]) -> Vec<(String, String)> {
    let Ok(Value::Array(instances)) = serde_json::from_slice::<Value>(answer) else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    for instance in &instances {
        let Some(name) = instance.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(devices) = instance.get("devices").and_then(Value::as_object) else {
            continue;
        };
        for device in devices.values() {
            let is_disk = device.get("type").and_then(Value::as_str) == Some("disk");
            if let (true, Some(source)) = (is_disk, device.get("source").and_then(Value::as_str)) {
                pairs.push((name.to_string(), source.to_string()));
            }
        }
    }
    pairs
}

/// One value of a meta file, as the awk of `iso_meta` finds it: the first line whose text before the first `=` is the key gives what follows
/// that `=`; a line that is the key and has no `=` gives itself. None when no line matches (or the file is missing).
fn meta_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| match line.split_once('=') {
        Some((name, value)) => (name == key).then(|| value.to_string()),
        None => (line == key).then(|| line.to_string()),
    })
}

fn read_limited(path: &std::path::Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(META_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether the name is one the shell's `*.[iI][sS][oO]` finds: ends in `.iso` in any case and does not start with a dot.
fn is_image_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 4
        && !name.starts_with('.')
        && bytes
            .get(bytes.len() - 4..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(b".iso"))
}

impl Iso for IsoFolder {
    fn dir(&self) -> Result<PathBuf, SystemError> {
        if let Some(dir) = &self.dir {
            return Ok(dir.clone());
        }
        let setting = self.parts.setting("isoDir")?.unwrap_or_default();
        Ok(PathBuf::from(if setting.is_empty() {
            DEFAULT_DIR
        } else {
            setting.as_str()
        }))
    }

    fn images(&self) -> Result<Vec<IsoImage>, SystemError> {
        let dir = self.dir()?;
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| is_image_name(name) && dir.join(name).is_file())
            .collect();
        // the shell sorts a glob; with LC_ALL=C that is byte order
        names.sort();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let attached = self.attached();
        let mut images = Vec::with_capacity(names.len());
        for name in names {
            let file = dir.join(&name);
            let meta = read_limited(&dir.join(format!("{name}.meta"))).unwrap_or_default();
            let path = format!("{}/{name}", dir.display());
            images.push(IsoImage {
                bytes: fs::symlink_metadata(&file).map_or(0, |data| data.len()),
                algo: meta_value(&meta, "algo"),
                hash: meta_value(&meta, "hash"),
                verified: meta_value(&meta, "verified"),
                source: meta_value(&meta, "source"),
                added: meta_value(&meta, "added"),
                used_by: attached
                    .iter()
                    .filter(|(_, source)| *source == path)
                    .map(|(instance, _)| instance.clone())
                    .collect(),
                name,
            });
        }
        Ok(images)
    }

    fn exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(IsoProbe::exists(&self.dir()?.join(name)))
    }

    fn source_file(&self, path: &str) -> Result<SourceFile, SystemError> {
        Ok(IsoProbe::source_file(std::path::Path::new(path)))
    }

    fn free_bytes(&self) -> Result<Option<u64>, SystemError> {
        Ok(self.probe.free_bytes(&self.dir()?))
    }

    fn remote_size(&self, url: &str) -> Result<u64, SystemError> {
        Ok(self.probe.remote_size(url))
    }

    fn remove_image(&self, name: &str) -> Result<(), SystemError> {
        IsoProbe::remove_image(&self.dir()?, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meta_value_is_what_follows_the_first_equals_of_the_first_such_line() {
        let text = "algo=sha256\nhash=a=b\nhash=second\nsource=\n";
        assert_eq!(meta_value(text, "algo").as_deref(), Some("sha256"));
        assert_eq!(meta_value(text, "hash").as_deref(), Some("a=b"));
        assert_eq!(meta_value(text, "source").as_deref(), Some(""));
        assert_eq!(meta_value(text, "added"), None);
        assert_eq!(meta_value("", "algo"), None);
        assert_eq!(meta_value("algo\n", "algo").as_deref(), Some("algo"));
    }

    #[test]
    fn an_image_name_ends_in_iso_in_any_case_and_has_no_leading_dot() {
        assert!(is_image_name("a.iso"));
        assert!(is_image_name("A.IsO"));
        assert!(!is_image_name(".iso"));
        assert!(!is_image_name("x.iso.meta"));
        assert!(!is_image_name("ä"));
    }

    #[test]
    fn disk_devices_of_all_instances_are_paired_with_their_instance() {
        let answer = br#"[{"name":"a","devices":{"d":{"type":"disk","source":"/x.iso"},"n":{"type":"nic"}}},{"name":"b"},{"name":"c","devices":{"d":{"type":"disk","source":"/y.iso"}}}]"#;
        assert_eq!(
            attached_in(answer),
            vec![("a".into(), "/x.iso".into()), ("c".into(), "/y.iso".into())]
        );
        assert!(attached_in(b"{}").is_empty());
        assert!(attached_in(b"garbage").is_empty());
    }
}
