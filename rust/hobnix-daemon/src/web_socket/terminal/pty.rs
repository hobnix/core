//! The pseudo-terminal of one browser terminal (#1432 step 5b-2b): the daemon keeps the master end and gives the slave end to the shell
//! through `hobnix_core::system::Shells`. Safe calls of `rustix` only; the daemon forbids `unsafe` code.

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The size a terminal starts with, before the page says its own.
const START_SIZE: (u16, u16) = (80, 24);

/// The master end of a pty: what the shell prints is read from it, what the person types is written to it.
#[derive(Debug)]
pub struct Master {
    file: File,
}

/// Opens a pty of the start size.
///
/// # Errors
/// The system has no pty to give (no `/dev/ptmx`, or all are in use).
pub fn open() -> io::Result<(Master, OwnedFd)> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let name = ptsname(&master, Vec::new())?;
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .open(Path::new(std::ffi::OsStr::from_bytes(name.to_bytes())))?;
    let master = Master {
        file: File::from(master),
    };
    master.resize(START_SIZE.0, START_SIZE.1)?;
    Ok((master, OwnedFd::from(slave)))
}

impl Master {
    /// Tells the terminal its size, in character cells; the shell learns of it with `SIGWINCH`.
    ///
    /// # Errors
    /// The system refused the size.
    pub fn resize(&self, columns: u16, rows: u16) -> io::Result<()> {
        tcsetwinsize(
            &self.file,
            Winsize {
                ws_row: rows,
                ws_col: columns,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        )?;
        Ok(())
    }

    /// Another handle to the same master, for the thread that reads while another writes.
    ///
    /// # Errors
    /// No file handle is left.
    pub fn try_clone(&self) -> io::Result<Master> {
        Ok(Master {
            file: self.file.try_clone()?,
        })
    }
}

impl Read for Master {
    /// What the shell printed. A pty whose shell ended gives an error (`EIO`) instead of the end of file: both mean the shell ended.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Write for Master {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests;
