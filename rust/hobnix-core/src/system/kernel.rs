//! The files of the kernel (ADR 0036 SA1), read as they are: `/proc/uptime`, `/dev/urandom`, the lock lines under `/proc/<pid>` and
//! the host name.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::flock::{self, FlockMode};
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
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

    /// Read. Fills all of `buf` from the random source of the kernel.
    ///
    /// # Errors
    /// `NotFound` when the source cannot give all the bytes; what `buf` holds then must not be used.
    fn fill_random(&self, buf: &mut [u8]) -> Result<(), SystemError>;

    /// Read. The flock mode by which process `pid` holds `file`, None when it holds none or cannot be asked.
    fn flock_mode(&self, pid: u32, file: &Path) -> Option<FlockMode>;
}

/// The [`Kernel`] of this machine.
#[derive(Debug)]
pub(crate) struct ProcKernel {
    uptime_file: PathBuf,
}

impl ProcKernel {
    pub(crate) fn new(config: &Config) -> ProcKernel {
        ProcKernel {
            uptime_file: config.uptime_file(),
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

    fn fill_random(&self, buf: &mut [u8]) -> Result<(), SystemError> {
        os_random(buf)
    }

    fn flock_mode(&self, pid: u32, file: &Path) -> Option<FlockMode> {
        flock::flock_mode(pid, file)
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
}
