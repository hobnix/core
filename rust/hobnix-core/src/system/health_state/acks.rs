//! The writes of the acknowledgements of the health check, as scripts/health-ack.sh does them (`ack`, `unack`, `resume`): the list is
//! appended to or rewritten through `<list>.tmp`, the pause of the bulk jobs is a file that is removed. There is no lock, as in the script
//! (a decision for 0.15: a byte-for-byte port; the lock is an item of 0.16).

use crate::system::config::Config;
use crate::system::writable::is_writable;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Where the acknowledgements and the pause are, and who is acting.
#[derive(Debug)]
pub(super) struct AckWriter {
    file: PathBuf,
    pause: PathBuf,
    actor: Option<String>,
    sudo_user: Option<String>,
    passwd: PathBuf,
    proc_root: PathBuf,
    script: String,
}

impl AckWriter {
    pub(super) fn new(config: &Config, file: PathBuf, pause: PathBuf) -> AckWriter {
        AckWriter {
            file,
            pause,
            actor: config.filled("HS_ACTOR").map(str::to_string),
            sudo_user: config.filled("SUDO_USER").map(str::to_string),
            passwd: config.passwd_file(),
            proc_root: config.proc_root(),
            script: config.filled("HS_HEALTH_ACK").map_or_else(
                || {
                    format!(
                        "{}/health-ack.sh",
                        config.scripts_folder().unwrap_or_default()
                    )
                },
                str::to_string,
            ),
        }
    }

    pub(super) fn script(&self) -> &str {
        &self.script
    }

    pub(super) fn path(&self) -> &Path {
        &self.file
    }

    /// `can_write`: `mkdir -p` the folder, then the file may be written, or it is not there and the folder may be written.
    pub(super) fn can_write(&self) -> bool {
        let folder = self
            .file
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        drop(fs::create_dir_all(folder));
        if !folder.is_dir() && fs::create_dir_all(folder).is_err() {
            return false;
        }
        if fs::symlink_metadata(&self.file).is_ok() {
            is_writable(&self.file)
        } else {
            is_writable(folder)
        }
    }

    /// `printf ... >> "$ack_file"`.
    pub(super) fn append(&self, line: &str) -> bool {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
            .and_then(|mut handle| handle.write_all(line.as_bytes()))
            .is_ok()
    }

    /// `awk ... > "$ack_file.tmp" && mv "$ack_file.tmp" "$ack_file"`.
    pub(super) fn replace(&self, text: &str) -> bool {
        let mut name = self.file.as_os_str().to_os_string();
        name.push(".tmp");
        let staged = PathBuf::from(name);
        let done = fs::write(&staged, text).is_ok() && fs::rename(&staged, &self.file).is_ok();
        if !done {
            drop(fs::remove_file(&staged));
        }
        done
    }

    /// `rm -f "$bulk_pause"`.
    pub(super) fn lift_pause(&self) {
        drop(fs::remove_file(&self.pause));
    }

    /// `who_am_i`: `${HS_ACTOR:-${SUDO_USER:-$(id -un)}}` with every byte outside `A-Za-z0-9._@ -` made `_`, cut to 80, `-` when empty.
    pub(super) fn who(&self) -> String {
        let raw = self
            .actor
            .clone()
            .or_else(|| self.sudo_user.clone())
            .unwrap_or_else(|| self.user_name());
        let cleaned: String = raw
            .bytes()
            .take(80)
            .map(|byte| {
                if byte.is_ascii_alphanumeric() || b"._@ -".contains(&byte) {
                    char::from(byte)
                } else {
                    '_'
                }
            })
            .collect();
        if cleaned.is_empty() {
            "-".to_string()
        } else {
            cleaned
        }
    }

    /// `id -un`: the name of the effective user; `root` when it cannot be told.
    fn user_name(&self) -> String {
        let status =
            fs::read_to_string(self.proc_root.join("self").join("status")).unwrap_or_default();
        let uid = status
            .lines()
            .find_map(|line| line.strip_prefix("Uid:"))
            .and_then(|rest| rest.split_whitespace().nth(1).map(str::to_string));
        let table = fs::read_to_string(&self.passwd).unwrap_or_default();
        uid.and_then(|uid| {
            table.lines().find_map(|line| {
                let mut columns = line.split(':');
                let name = columns.next()?;
                (columns.nth(1) == Some(uid.as_str())).then(|| name.to_string())
            })
        })
        .unwrap_or_else(|| "root".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writer(tag: &str) -> (AckWriter, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hobnix-acks-{tag}-{}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        let writer = AckWriter {
            file: dir.join("sub").join("health-ack"),
            pause: dir.join("paused"),
            actor: None,
            sudo_user: None,
            passwd: dir.join("passwd"),
            proc_root: dir.join("proc"),
            script: String::new(),
        };
        (writer, dir)
    }

    #[test]
    fn the_folder_is_made_and_lines_are_appended_then_the_list_is_replaced() {
        let (writer, _) = writer("write");
        assert!(writer.can_write());
        assert!(writer.append("a\t1\n"));
        assert!(writer.append("b\t2\n"));
        assert_eq!(
            fs::read_to_string(&writer.file).expect("file"),
            "a\t1\nb\t2\n"
        );
        assert!(writer.replace("b\t2\n"));
        assert_eq!(fs::read_to_string(&writer.file).expect("file"), "b\t2\n");
        assert!(!writer.file.with_extension("tmp").exists());
    }

    #[test]
    fn the_pause_is_lifted_and_a_missing_one_is_no_error() {
        let (writer, dir) = writer("pause");
        fs::create_dir_all(&dir).expect("folder");
        fs::write(&writer.pause, "keys=a\n").expect("file");
        writer.lift_pause();
        assert!(!writer.pause.exists());
        writer.lift_pause();
    }

    #[test]
    fn the_name_of_the_actor_is_cleaned_and_cut() {
        let (mut writer, _) = writer("who");
        writer.actor = Some("ann@home ü\tx".to_string());
        assert_eq!(writer.who(), "ann@home ___x");
        writer.actor = Some("a".repeat(100));
        assert_eq!(writer.who().len(), 80);
        writer.actor = None;
        writer.sudo_user = Some("bob".to_string());
        assert_eq!(writer.who(), "bob");
        writer.sudo_user = None;
        // no table of users: root
        assert_eq!(writer.who(), "root");
    }

    #[test]
    fn the_effective_user_is_looked_up_in_the_table() {
        let (mut writer, dir) = writer("passwd");
        fs::create_dir_all(dir.join("proc").join("self")).expect("folder");
        fs::write(
            dir.join("proc").join("self").join("status"),
            "Uid:\t1000\t1001\t1000\t1000\n",
        )
        .expect("status");
        fs::write(
            &writer.passwd,
            "root:x:0:0::/root:/bin/sh\nann:x:1001:1001::/home/ann:/bin/sh\n",
        )
        .expect("passwd");
        writer.actor = None;
        assert_eq!(writer.who(), "ann");
    }
}
