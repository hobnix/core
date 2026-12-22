//! The memory of the channels that took the last message about a problem (`.told` in the folder of the channels, written by notify.sh): the health
//! check forgets the problems that are gone (`chan_told_prune` of scripts/lib/channels.sh).

use crate::system::writable::is_writable;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// `awk -F'\t' '$1 in keep'` over the file, written through a staged file; a file that cannot be written is left alone.
pub(super) fn prune(folder: &Path, keep: &[String]) {
    let file = folder.join(".told");
    if !is_writable(&file) {
        return;
    }
    // `printf '%s\n' "${keys[@]:-}"` is one empty line for no key at all, and an empty key is a key
    let wanted: BTreeSet<&str> = if keep.is_empty() {
        BTreeSet::from([""])
    } else {
        keep.iter().map(String::as_str).collect()
    };
    let Ok(bytes) = fs::read(&file) else {
        return;
    };
    let text = String::from_utf8_lossy(&bytes);
    // a text that ends with a newline has an empty last piece, where awk reads no record
    let mut records: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') || text.is_empty() {
        records.pop();
    }
    let mut kept = String::new();
    for record in records {
        if wanted.contains(record.split('\t').next().unwrap_or_default()) {
            kept.push_str(record);
            kept.push('\n');
        }
    }
    let mut name = file.clone().into_os_string();
    name.push(".new");
    let staged = PathBuf::from(name);
    if fs::write(&staged, kept).is_err() || fs::rename(&staged, &file).is_err() {
        drop(fs::remove_file(&staged));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hobnix-told-{tag}-{}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        fs::create_dir_all(&path).expect("a folder");
        path
    }

    fn keys(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_string()).collect()
    }

    #[test]
    fn only_the_rows_of_the_open_problems_stay() {
        let dir = folder("rows");
        fs::write(
            dir.join(".told"),
            "a\t1\tntfy\nb\t2\tmail\na\t3\tx\nc\t4\tlast",
        )
        .expect("file");
        prune(&dir, &keys(&["a", "c"]));
        assert_eq!(
            fs::read_to_string(dir.join(".told")).expect("file"),
            "a\t1\tntfy\na\t3\tx\nc\t4\tlast\n"
        );
        assert!(!dir.join(".told.new").exists());
    }

    #[test]
    fn no_problem_keeps_only_a_row_without_a_key() {
        let dir = folder("none");
        fs::write(dir.join(".told"), "a\t1\tx\n\t2\ty\n").expect("file");
        prune(&dir, &[]);
        assert_eq!(
            fs::read_to_string(dir.join(".told")).expect("file"),
            "\t2\ty\n"
        );
    }

    #[test]
    fn a_missing_file_is_not_made() {
        let dir = folder("missing");
        prune(&dir, &keys(&["a"]));
        assert!(!dir.join(".told").exists());
    }
}
