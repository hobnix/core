//! What `git ls-tree -r -l -z <commit>:<path>` says about a package folder, checked before any file is read: only regular files, safe names, the
//! caps, no two names that differ in case only. Every refusal has a text of its own, none is the text of a tree hash that does not match.

use std::collections::BTreeSet;

/// The most files a package folder may have.
pub(super) const MAX_FILES: usize = 10_000;
/// The largest file of a package folder.
pub(super) const MAX_FILE_BYTES: u64 = 32 << 20;
/// The most bytes all files of a package folder may have together.
pub(super) const MAX_TOTAL_BYTES: u64 = 64 << 20;

/// One entry of the listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) mode: String,
    pub(super) id: String,
    pub(super) size: u64,
    pub(super) path: String,
}

impl Entry {
    pub(super) fn is_executable(&self) -> bool {
        self.mode == "100755"
    }
}

/// The entries of the listing; Err names what is wrong with it (a name that is not UTF-8, a line that is not one of git's).
pub(super) fn parse(output: &[u8]) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for record in output
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
    {
        let at = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or("the listing of the files is not as git writes it")?;
        let (head, name) = record.split_at(at);
        let head = std::str::from_utf8(head)
            .map_err(|_not_text| "the listing of the files is not as git writes it")?;
        let path = std::str::from_utf8(name.get(1..).unwrap_or_default())
            .map_err(|_not_utf8| "a file name is not UTF-8")?;
        let mut fields = head.split_whitespace();
        let (Some(mode), Some(_kind), Some(id), Some(size), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err("the listing of the files is not as git writes it".to_string());
        };
        entries.push(Entry {
            mode: mode.to_string(),
            id: id.to_string(),
            // `-` is a submodule (it has no size); `BAD` a blob the clone does not have: both are refused as the files they are
            size: size.parse().unwrap_or(u64::MAX),
            path: path.to_string(),
        });
    }
    Ok(entries)
}

/// The first thing that is wrong with the listing, None when the package folder may be read.
pub(super) fn problem(entries: &[Entry]) -> Option<String> {
    if entries.len() > MAX_FILES {
        return Some(format!("the package has more than {MAX_FILES} files"));
    }
    let mut total: u64 = 0;
    let mut folded = BTreeSet::new();
    for entry in entries {
        let path = &entry.path;
        if !matches!(entry.mode.as_str(), "100644" | "100755") {
            return Some(format!(
                "{path}: only regular files are allowed in a package (mode {})",
                entry.mode
            ));
        }
        if path
            .split('/')
            .any(|part| matches!(part, "" | "." | ".." | ".git"))
            || path.contains(['\\', '\0'])
        {
            return Some(format!("{path}: this path is not allowed"));
        }
        if let Some(last) = path.rsplit('/').next()
            && matches!(last, ".gitattributes" | ".gitmodules")
        {
            return Some(format!("{path}: {last} is not allowed"));
        }
        if entry.size > MAX_FILE_BYTES {
            return Some(format!(
                "{path}: the file is larger than {MAX_FILE_BYTES} bytes"
            ));
        }
        total = total.saturating_add(entry.size);
        if !folded.insert(path.to_lowercase()) {
            return Some(format!(
                "{path}: two files have names that differ in case only"
            ));
        }
    }
    (total > MAX_TOTAL_BYTES).then(|| {
        format!("the files of the package are larger than {MAX_TOTAL_BYTES} bytes together")
    })
}
