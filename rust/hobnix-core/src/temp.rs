//! Unique temp folder names for tests (issue #1827).
//!
//! Cargo runs the tests of one crate in one process, in parallel. A name built from the process id alone, or from a counter of one module,
//! is the same for two tests, and the setup of one deletes the folder of the other. One counter for the whole process makes every name
//! unique, so a test deletes only its own folder.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A path under the system temp folder, `<prefix>-<pid>-<n>`, that no other call of this process returns. The folder is not created.
pub fn unique_dir(prefix: &str) -> PathBuf {
    let number = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{number}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn many_threads_with_the_same_prefix_get_different_folders() {
        let threads: Vec<_> = (0..16)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..200)
                        .map(|_| unique_dir("hobnix-same"))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let all: Vec<PathBuf> = threads
            .into_iter()
            .flat_map(|handle| handle.join().expect("thread"))
            .collect();
        let distinct: BTreeSet<_> = all.iter().collect();
        assert_eq!(distinct.len(), all.len());
    }

    #[test]
    fn a_folder_is_deleted_only_by_the_test_that_made_it() {
        let threads: Vec<_> = (0..16)
            .map(|index| {
                std::thread::spawn(move || {
                    let dir = unique_dir("hobnix-own");
                    std::fs::remove_dir_all(&dir).unwrap_or_default();
                    std::fs::create_dir_all(&dir).expect("dir");
                    std::fs::write(dir.join("file"), index.to_string()).expect("file");
                    std::thread::yield_now();
                    let seen =
                        std::fs::read_to_string(dir.join("file")).expect("own file is still there");
                    std::fs::remove_dir_all(&dir).unwrap_or_default();
                    seen == index.to_string()
                })
            })
            .collect();
        for thread in threads {
            assert!(thread.join().expect("thread"));
        }
    }
}
