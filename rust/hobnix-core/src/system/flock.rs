//! Which `flock` another process holds on a file, as `lock_fd_mode` of `scripts/lib/bulklock.sh` reads it: the descriptors of the
//! process under `/proc/<pid>/fd` and the `lock:` lines of their `fdinfo`.

use std::fs::{self, File, Metadata};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const PROC: &str = "/proc";
/// An `fdinfo` file is a few lines; one with more is not read further.
const FDINFO_LIMIT: u64 = 64 * 1024;

/// How a `flock` is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlockMode {
    /// Shared (`flock -s`).
    Read,
    /// Exclusive (`flock -x`).
    Write,
}

/// The mode by which process `pid` holds `file`; None when it holds none or cannot be asked.
pub(super) fn flock_mode(pid: u32, file: &Path) -> Option<FlockMode> {
    let wanted = fs::metadata(file).ok()?;
    let process = Path::new(PROC).join(pid.to_string());
    fs::read_dir(process.join("fd"))
        .ok()?
        .flatten()
        .filter(|entry| is_same_file(&entry.path(), &wanted))
        .find_map(|entry| mode_in_fdinfo(&process.join("fdinfo").join(entry.file_name())))
}

/// The descriptor link leads to the file: the same device and inode.
fn is_same_file(link: &Path, wanted: &Metadata) -> bool {
    fs::metadata(link).is_ok_and(|found| found.dev() == wanted.dev() && found.ino() == wanted.ino())
}

fn mode_in_fdinfo(path: &Path) -> Option<FlockMode> {
    let mut text = Vec::new();
    File::open(path)
        .ok()?
        .take(FDINFO_LIMIT)
        .read_to_end(&mut text)
        .ok()?;
    String::from_utf8_lossy(&text)
        .lines()
        .find_map(lock_line_mode)
}

/// `lock:  1: FLOCK  ADVISORY  WRITE 4321 00:1a:99 0 EOF`: the mode of a `flock` line, None for any other line.
fn lock_line_mode(line: &str) -> Option<FlockMode> {
    let mut words = line.split_whitespace();
    if words.next()? != "lock:" || words.nth(1)? != "FLOCK" {
        return None;
    }
    match words.nth(1)? {
        "WRITE" => Some(FlockMode::Write),
        "READ" => Some(FlockMode::Read),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    #[test]
    fn only_a_flock_line_gives_a_mode() {
        for (line, mode) in [
            (
                "lock:\t1: FLOCK  ADVISORY  WRITE 4321 00:1a:99 0 EOF",
                Some(FlockMode::Write),
            ),
            (
                "lock:\t2: FLOCK  ADVISORY  READ 4321 00:1a:99 0 EOF",
                Some(FlockMode::Read),
            ),
            ("lock:\t1: POSIX  ADVISORY  WRITE 4321 00:1a:99 0 EOF", None),
            ("flags:\t0102001", None),
            ("lock:", None),
            ("", None),
        ] {
            assert_eq!(lock_line_mode(line), mode, "{line}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernel_names_the_mode_of_this_process() {
        let folder = TempDir::new("flock-mode");
        let path = folder.0.join("lock");
        let held = File::create(&path).expect("file");
        let pid = std::process::id();
        assert_eq!(flock_mode(pid, &path), None);
        held.lock_shared().expect("shared");
        assert_eq!(flock_mode(pid, &path), Some(FlockMode::Read));
        held.unlock().expect("unlock");
        held.lock().expect("exclusive");
        assert_eq!(flock_mode(pid, &path), Some(FlockMode::Write));
        drop(held);
        assert_eq!(flock_mode(pid, &path), None);
        assert_eq!(flock_mode(pid, &folder.0.join("missing")), None);
    }
}
