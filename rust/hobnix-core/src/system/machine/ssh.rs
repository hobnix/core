//! What the SSH keys of `machine.toml` need from the system: the connection of a session, the log of `sshd` and the key file `ssh-keygen`
//! reads. Pure text and a temporary file; the adapter in machine.rs runs the programs.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

impl super::MachineTool {
    /// The `SSH_CONNECTION` of this process or of the nearest parent that has one, as scripts/ssh-key.sh finds it (sudo drops the
    /// variable, and root can read the environment of a parent).
    pub(super) fn connection(&self) -> Option<String> {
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
}

/// The value of `SSH_CONNECTION` in the text of `/proc/<pid>/environ` (names and values ended by NUL).
pub(super) fn connection_in(environ: &[u8]) -> Option<String> {
    environ
        .split(|byte| *byte == 0)
        .find_map(|entry| entry.strip_prefix(b"SSH_CONNECTION="))
        .map(|value| String::from_utf8_lossy(value).into_owned())
        .filter(|value| !value.is_empty())
}

/// The parent: the fourth word of `/proc/<pid>/stat`, as `awk '{ print $4 }'` takes it.
pub(super) fn parent_of(stat: &str) -> Option<u32> {
    stat.split_whitespace().nth(3)?.parse().ok()
}

/// The fingerprint of the last public-key login from `ip` and `port` in the log: the last word that starts with `SHA256:` of the
/// last line `Accepted publickey ... from <ip> port <port> ...`.
pub(super) fn fingerprint_in_log(log: &str, ip: &str, port: &str) -> Option<String> {
    let origin = format!("from {ip} port {port} ");
    let line = log
        .lines()
        .rfind(|line| line.contains("Accepted publickey") && line.contains(&origin))?;
    let (_, after_space) = line.rsplit_once(" SHA256:")?;
    let word = after_space.split(' ').next()?;
    Some(format!("SHA256:{word}"))
}

/// The first word of the first line `ssh-keygen -l` writes after the bits: `256 SHA256:... comment (ED25519)`.
pub(super) fn fingerprint_of(listing: &str) -> Option<String> {
    let word = listing.lines().next()?.split_whitespace().nth(1)?;
    Some(word.to_string())
}

pub(super) static TEMPORARY_FILES: AtomicU32 = AtomicU32::new(0);

/// A file of the owner alone, with `text`, removed when it goes out of scope. `ssh-keygen` reads a key from a file.
pub(super) struct KeyFile(PathBuf);

impl KeyFile {
    pub(super) fn with(text: &str) -> std::io::Result<KeyFile> {
        let name = format!(
            "hobnix-key-{}-{}",
            std::process::id(),
            TEMPORARY_FILES.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let file_of = KeyFile(path);
        writeln!(file, "{text}")?;
        Ok(file_of)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        // a file that cannot be removed holds only a public key
        drop(fs::remove_file(&self.0));
    }
}
