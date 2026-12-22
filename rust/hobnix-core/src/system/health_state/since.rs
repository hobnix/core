//! The file of the times of the health check (`health-since`): written at each run that can write it, as scripts/health-check.sh does.

use crate::system::writable::is_writable;
use std::fs;
use std::path::{Path, PathBuf};

/// The file of the times.
#[derive(Debug)]
pub(super) struct SinceFile {
    path: PathBuf,
}

impl SinceFile {
    pub(super) fn new(path: PathBuf) -> SinceFile {
        SinceFile { path }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// `mkdir -p "$(dirname f)"; [ -w dir ] && { [ ! -e f ] || [ -w f ]; }`: the folder is made, then the file may be written.
    pub(super) fn is_writable(&self) -> bool {
        let folder = self
            .path
            .parent()
            .map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf);
        let folder = if folder.as_os_str().is_empty() {
            Path::new(".").to_path_buf()
        } else {
            folder
        };
        // a folder that cannot be made is a folder that cannot be written: the check below says so
        drop(fs::create_dir_all(&folder));
        is_writable(&folder)
            && (fs::symlink_metadata(&self.path).is_err() || is_writable(&self.path))
    }

    /// `{ ... } > f.new && mv f.new f || rm -f f.new`: the text replaces the file at once or the file stays as it was.
    pub(super) fn replace(&self, text: &str) {
        let mut name = self.path.clone().into_os_string();
        name.push(".new");
        let staged = PathBuf::from(name);
        if fs::write(&staged, text).is_err() || fs::rename(&staged, &self.path).is_err() {
            drop(fs::remove_file(&staged));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hobnix-since-{tag}-{}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        path
    }

    #[test]
    fn the_folder_is_made_and_the_file_replaced_at_once() {
        let dir = folder("write");
        let file = SinceFile::new(dir.join("sub").join("health-since"));
        assert!(file.is_writable());
        file.replace("a\t1\n");
        assert_eq!(fs::read_to_string(file.path()).expect("file"), "a\t1\n");
        file.replace("");
        assert_eq!(fs::read_to_string(file.path()).expect("file"), "");
        assert!(!dir.join("sub").join("health-since.new").exists());
    }

    #[test]
    fn a_path_below_a_file_leaves_nothing_behind() {
        let dir = folder("below");
        fs::create_dir_all(&dir).expect("folder");
        fs::write(dir.join("plain"), "x").expect("file");
        let file = SinceFile::new(dir.join("plain").join("health-since"));
        // as in the script, a file counts as a writable folder for root; the write itself then fails and leaves nothing
        file.replace("a\t1\n");
        assert!(!dir.join("plain").join("health-since").exists());
    }
}
