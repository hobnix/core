//! The holder labels next to the lock files (`<file>.holder`, `pid\tunit\tjob\twhat`, as `ilock_write_holder` writes them) and the
//! refusal that names a holder. The kernel lock is the ownership; a label is only a name.

use super::LockKey;
use crate::system::Kernel;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// A label is one short line; a longer file is not read further.
const LABEL_LIMIT: u64 = 4 * 1024;

/// What the label says about a holder: the same four fields as ilock.sh, the process id being that of this process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Label {
    /// The systemd unit of the job, such as `hs-job-shell-1`.
    pub unit: Option<String>,
    /// The id of the job.
    pub job: Option<String>,
    /// What the holder does, such as `instance start`.
    pub what: String,
}

impl Label {
    fn line(&self, pid: u32) -> String {
        let field = |value: &Option<String>| {
            value
                .as_deref()
                .filter(|text| !text.is_empty())
                .map_or_else(|| "-".to_string(), shown)
        };
        format!(
            "{pid}\t{}\t{}\t{}\n",
            field(&self.unit),
            field(&self.job),
            shown(&self.what)
        )
    }
}

/// Who is in the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    /// The lock that is taken.
    pub key: LockKey,
    /// `<what> (job <unit>)` of the holder when its label is current, else None ("another command").
    pub holder: Option<String>,
}

/// The texts of ilock.sh; the storage lock has one of the same form (JR13).
impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let holder = self.holder.as_deref().unwrap_or("another command");
        match &self.key {
            LockKey::Storage => write!(f, "the storage is being changed by {holder}"),
            LockKey::AllInstances(_) => write!(f, "all instances are being changed by {holder}"),
            LockKey::Instance(name) => write!(f, "'{name}' is being changed by {holder}"),
        }?;
        f.write_str("; try again when it is done.")
    }
}

impl std::error::Error for Busy {}

/// `<file>.holder`.
pub(super) fn label_path(file: &Path) -> PathBuf {
    with_suffix(file, ".holder")
}

fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(file.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

/// Control characters shown as a space, as ilock.sh does.
fn shown(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Labels `file` for this process: a temporary file, then a rename. A label only: when it cannot be written, a refusal says
/// "another command".
pub(super) fn write_label(file: &Path, label: &Label) {
    let pid = std::process::id();
    let temporary = with_suffix(file, &format!(".holder.{pid}"));
    let written = write_file(&temporary, &label.line(pid))
        .and_then(|()| fs::rename(&temporary, label_path(file)));
    if written.is_err() && fs::remove_file(&temporary).is_err() {
        // Nothing more to do: the label is missing, and so is the temporary file most often.
    }
}

fn write_file(path: &Path, line: &str) -> std::io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Removes the label of `file` when it names this process; called while the lock is still held.
pub(super) fn remove_own_label(file: &Path) {
    let path = label_path(file);
    let is_own = read_fields(&path).is_some_and(|fields| fields.pid == std::process::id());
    if is_own && fs::remove_file(&path).is_err() {
        // A label that stays names a process that no longer holds the lock: it is not believed (see `holder`).
    }
}

struct Fields {
    pid: u32,
    unit: String,
    what: String,
}

fn read_fields(path: &Path) -> Option<Fields> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(LABEL_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut fields = text.lines().next()?.splitn(4, '\t');
    let pid = fields.next()?;
    if pid.is_empty() || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let pid = pid.parse().ok()?;
    let unit = fields.next()?.to_string();
    let what = fields.nth(1)?.to_string();
    Some(Fields { pid, unit, what })
}

/// `<what> (job <unit>)` of the label of `file`, only while the process it names still holds that lock: labels of commands that
/// ended stay on disk.
pub(super) fn holder(file: &Path, kernel: &dyn Kernel) -> Option<String> {
    let fields = read_fields(&label_path(file))?;
    kernel.flock_mode(fields.pid, file)?;
    let what = shown(fields.what.trim_end());
    Some(match fields.unit.as_str() {
        "-" => what,
        unit => format!("{what} (job {})", shown(unit)),
    })
}
