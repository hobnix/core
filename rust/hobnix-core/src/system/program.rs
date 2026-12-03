//! A program by its absolute path (ADR 0036 SA6). The look through `PATH` happens once, when the configuration is built.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A program the runner can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    path: PathBuf,
}

impl Program {
    /// The program called `name`: a name with a `/` is a path (a relative one counts from the working folder), any other is the first
    /// file of that name in the folders of `search_path` that may be run. None when there is none.
    pub(crate) fn find(name: &str, search_path: &OsStr) -> Option<Program> {
        let found = if name.contains('/') {
            Some(PathBuf::from(name))
        } else {
            std::env::split_paths(search_path)
                .map(|folder| folder.join(name))
                .find(|candidate| is_runnable(candidate))
        };
        let path = std::path::absolute(found?).ok()?;
        Some(Program { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

fn is_runnable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_in_the_search_path() {
        let search_path = std::env::var_os("PATH").expect("PATH");
        let shell = Program::find("sh", &search_path).expect("sh");
        assert!(shell.path().is_absolute());
        assert!(shell.path().ends_with("sh"));
        assert_eq!(Program::find("no-such-program-here", &search_path), None);
        assert_eq!(Program::find("sh", OsStr::new("/nonexistent")), None);
    }

    #[test]
    fn a_path_is_made_absolute_without_a_search() {
        let relative = Program::find("bin/tool", OsStr::new("")).expect("a path");
        assert!(relative.path().is_absolute());
        assert!(relative.path().ends_with("bin/tool"));
        let absolute = Program::find("/opt/tool", OsStr::new("")).expect("a path");
        assert_eq!(absolute.path(), Path::new("/opt/tool"));
    }
}
