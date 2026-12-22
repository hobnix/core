//! The files of the kernel (ADR 0036 SA1), read as they are: `/proc/uptime`, `/dev/urandom`, the lock lines under `/proc/<pid>` and
//! the host name.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::flock::{self, FlockMode};
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};

const RANDOM_DEVICE: &str = "/dev/urandom";

const HOST_NAME_FILE: &str = "/proc/sys/kernel/hostname";

/// The kernel.
pub trait Kernel: fmt::Debug + Send + Sync {
    /// Read. Seconds since boot.
    ///
    /// # Errors
    /// `NotFound` when the file cannot be read, `Unparsable` when it does not start with a number.
    fn uptime_seconds(&self) -> Result<f64, SystemError>;

    /// Read. The CPU seconds this process and the children it has waited for have used (`utime`, `stime`, `cutime` and `cstime` of
    /// `/proc/self/stat`), as `getrusage` of self and children gives them.
    ///
    /// # Errors
    /// `NotFound` when the file cannot be read, `Unparsable` when it is not a stat line.
    fn process_cpu_seconds(&self) -> Result<f64, SystemError>;

    /// Read. Fills all of `buf` from the random source of the kernel.
    ///
    /// # Errors
    /// `NotFound` when the source cannot give all the bytes; what `buf` holds then must not be used.
    fn fill_random(&self, buf: &mut [u8]) -> Result<(), SystemError>;

    /// Read. The flock mode by which process `pid` holds `file`, None when it holds none or cannot be asked.
    fn flock_mode(&self, pid: u32, file: &Path) -> Option<FlockMode>;

    /// Read. Whether `path`, followed through links, is a block device (`[ -b <path> ]`); false when it is not there or cannot be asked.
    fn is_block_device(&self, path: &Path) -> bool;
}

/// The [`Kernel`] of this machine.
#[derive(Debug)]
pub(crate) struct ProcKernel {
    uptime_file: PathBuf,
    stat_file: PathBuf,
}

/// The file of the process's own times.
const SELF_STAT_FILE: &str = "/proc/self/stat";

/// The clock ticks a second of the times in `stat`: `USER_HZ`, 100 on every Linux.
const TICKS_PER_SECOND: f64 = 100.0;

/// The CPU seconds of a line of `/proc/<pid>/stat`: the fields after the name in brackets, which may hold spaces and brackets itself,
/// count from the state (field 3); user, system, children's user and children's system time are fields 14 to 17.
fn cpu_seconds_of(stat: &str) -> Option<f64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    let ticks: u64 = fields
        .get(11..15)?
        .iter()
        .map(|field| field.parse::<u64>().ok())
        .sum::<Option<u64>>()?;
    Some(f64::from(u32::try_from(ticks).unwrap_or(u32::MAX)) / TICKS_PER_SECOND)
}

impl ProcKernel {
    pub(crate) fn new(config: &Config) -> ProcKernel {
        ProcKernel {
            uptime_file: config.uptime_file(),
            stat_file: PathBuf::from(SELF_STAT_FILE),
        }
    }

    fn uptime_error(&self, kind: SystemErrorKind) -> SystemError {
        let file = self.uptime_file.display().to_string();
        SystemError::new(SystemName::Kernel, "read the uptime from", file, kind)
    }
}

impl Kernel for ProcKernel {
    fn uptime_seconds(&self) -> Result<f64, SystemError> {
        let text = fs::read_to_string(&self.uptime_file)
            .map_err(|error| self.uptime_error(SystemErrorKind::NotFound).because(error))?;
        text.split_whitespace()
            .next()
            .and_then(|word| word.parse().ok())
            .ok_or_else(|| self.uptime_error(SystemErrorKind::Unparsable))
    }

    fn process_cpu_seconds(&self) -> Result<f64, SystemError> {
        let file = self.stat_file.display().to_string();
        let error = |kind| {
            SystemError::new(
                SystemName::Kernel,
                "read the CPU time from",
                file.clone(),
                kind,
            )
        };
        let text = fs::read_to_string(&self.stat_file)
            .map_err(|source| error(SystemErrorKind::NotFound).because(source))?;
        cpu_seconds_of(&text).ok_or_else(|| error(SystemErrorKind::Unparsable))
    }

    fn fill_random(&self, buf: &mut [u8]) -> Result<(), SystemError> {
        os_random(buf)
    }

    fn flock_mode(&self, pid: u32, file: &Path) -> Option<FlockMode> {
        flock::flock_mode(pid, file)
    }

    fn is_block_device(&self, path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|meta| meta.file_type().is_block_device())
    }
}

/// Fills all of `buf` from the random source of the kernel, for the code of the core that has no [`super::Host`] at hand.
pub(crate) fn os_random(buf: &mut [u8]) -> Result<(), SystemError> {
    File::open(RANDOM_DEVICE)
        .and_then(|mut file| file.read_exact(buf))
        .map_err(|error| {
            SystemError::new(
                SystemName::Kernel,
                "read",
                RANDOM_DEVICE,
                SystemErrorKind::NotFound,
            )
            .because(error)
        })
}

/// The kernel's name of this machine, what `gethostname` gives (the web role reads it when the start file has none, as web-serve.py's
/// `socket.gethostname()`). None when it cannot be read or is empty.
#[must_use]
pub fn host_name() -> Option<String> {
    let text = fs::read_to_string(HOST_NAME_FILE).ok()?;
    let name = text.trim_end_matches('\n');
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::remove_directory;

    fn kernel_reading(file: &str) -> ProcKernel {
        ProcKernel::new(&Config::from_variables([("HS_UPTIME_FILE", file)]))
    }

    #[test]
    fn uptime_is_read_from_the_configured_file() {
        let folder = std::env::temp_dir().join(format!("hobnix-uptime-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("folder");
        let file = folder.join("uptime");
        let kernel = kernel_reading(file.to_str().expect("UTF-8"));
        fs::write(&file, "250.5 100.0\n").expect("write");
        assert!(matches!(kernel.uptime_seconds(), Ok(seconds) if (seconds - 250.5).abs() < 1e-9));
        fs::write(&file, "soon\n").expect("write");
        let error = kernel.uptime_seconds().expect_err("no number");
        assert_eq!(*error.kind(), SystemErrorKind::Unparsable);
        remove_directory(&folder);
    }

    #[test]
    fn an_unreadable_uptime_file_is_an_error() {
        let error = kernel_reading("/nonexistent/uptime")
            .uptime_seconds()
            .expect_err("not there");
        assert_eq!(*error.kind(), SystemErrorKind::NotFound);
        assert_eq!(
            error.to_string(),
            "kernel read the uptime from /nonexistent/uptime: not found"
        );
    }

    #[test]
    fn the_host_name_has_no_line_end() {
        let name = host_name().expect("a host name");
        assert!(!name.contains('\n'));
    }

    #[test]
    fn the_random_source_fills_the_whole_buffer() {
        let (mut first, mut second) = ([0u8; 32], [0u8; 32]);
        os_random(&mut first).expect("random");
        os_random(&mut second).expect("random");
        assert_ne!(first, second);
    }

    #[test]
    fn the_cpu_time_adds_user_system_and_the_children() {
        // the name may hold spaces and brackets; fields 14 to 17 are 150 + 50 + 30 + 20 ticks
        let line = "123 (my (odd) name) S 1 2 3 4 5 6 7 8 9 10 150 50 30 20 21 22 23";
        assert_eq!(cpu_seconds_of(line), Some(2.5));
        assert_eq!(cpu_seconds_of("123 (x) S 1 2"), None);
        assert_eq!(cpu_seconds_of("no brackets"), None);
        assert_eq!(cpu_seconds_of("1 (x) S 1 2 3 4 5 6 7 8 9 10 a b c d"), None);
    }

    #[test]
    fn only_a_block_device_is_one() {
        let kernel = kernel_reading("/nonexistent/uptime");
        assert!(!kernel.is_block_device(Path::new("/nonexistent")));
        assert!(!kernel.is_block_device(Path::new("/dev/null")));
        let file = std::env::temp_dir().join(format!("hobnix-blockdev-{}", std::process::id()));
        fs::write(&file, "x").expect("write");
        assert!(!kernel.is_block_device(&file));
        fs::remove_file(&file).expect("remove");
    }

    #[test]
    fn this_process_has_used_some_cpu_time() {
        let kernel = ProcKernel::new(&Config::from_variables([("PATH", "/bin")]));
        let seconds = kernel
            .process_cpu_seconds()
            .expect("the stat file of this process");
        assert!(seconds.is_finite() && seconds >= 0.0);
    }
}
