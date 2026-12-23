//! The tree hash of a package folder (`tree_hash` of `scripts/lib/pkg_index.py`): sha256 of the lines `<mode> <size> <sha256 of the content> <path>`,
//! sorted by the bytes of the path, mode 755 for an executable file and 644 for any other. It is what the signed index names for a package.

use crate::auth::hex;
use sha2::{Digest, Sha256};
use std::fmt::Write;

/// One file as the hash sees it.
pub(super) struct HashedFile<'content> {
    pub(super) path: &'content str,
    pub(super) is_executable: bool,
    pub(super) content: &'content [u8],
}

/// `sha256:<hex>` over the files, whatever order they come in.
pub(super) fn tree_hash(files: &[HashedFile<'_>]) -> String {
    let mut lines: Vec<(&[u8], String)> = files
        .iter()
        .map(|file| {
            let mut line = String::new();
            // writing to a String cannot fail
            let _written = writeln!(
                line,
                "{} {} {} {}",
                if file.is_executable { "755" } else { "644" },
                file.content.len(),
                hex(&Sha256::digest(file.content)),
                file.path
            );
            (file.path.as_bytes(), line)
        })
        .collect();
    lines.sort();
    let mut digest = Sha256::new();
    for (_path, line) in &lines {
        digest.update(line.as_bytes());
    }
    format!("sha256:{}", hex(&digest.finalize()))
}
