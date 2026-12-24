//! The comparison of the drill: each restored file against the live one. It only reads, and never follows a link below the target.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// How one file of the drill ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Restored, and the live file has the same content.
    Identical,
    /// Restored, and the live file differs (it changed since the backup).
    Changed,
    /// Restored, and there is no live file any more.
    Gone,
    /// Not restored: nothing there, not a plain file, or behind a link.
    Missing,
}

impl Verdict {
    /// The word of the machine line.
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Identical => "identical",
            Verdict::Changed => "changed",
            Verdict::Gone => "gone",
            Verdict::Missing => "missing",
        }
    }
}

/// The result for one picked path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrillRow {
    /// How it ended.
    pub verdict: Verdict,
    /// The full original path.
    pub path: String,
    /// The size of the restored file in bytes; none when it was not restored.
    pub size: Option<u64>,
}

impl DrillRow {
    /// `verdict<TAB>path<TAB>size`, `-` for no size; tab, line feed and backslash in the path are escaped.
    pub fn line(&self) -> String {
        let size = self
            .size
            .map_or_else(|| "-".to_string(), |size| size.to_string());
        let mut path = String::with_capacity(self.path.len());
        for character in self.path.chars() {
            match character {
                '\t' => path.push_str("\\t"),
                '\n' => path.push_str("\\n"),
                '\r' => path.push_str("\\r"),
                '\\' => path.push_str("\\\\"),
                other => path.push(other),
            }
        }
        format!("{}\t{path}\t{size}", self.verdict.word())
    }
}

/// The restored file of `path` below `target` and its size: every part is looked at without following links, the last one must be a plain
/// file, and a `..` in the path is not trusted.
fn restored(target: &Path, path: &str) -> Option<(PathBuf, u64)> {
    let mut found = target.to_path_buf();
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        match part {
            Component::RootDir => continue,
            Component::Normal(name) => found.push(name),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => return None,
        }
        let meta = fs::symlink_metadata(&found).ok()?;
        let is_last = parts.peek().is_none();
        if is_last {
            return meta.is_file().then_some((found, meta.len()));
        }
        if !meta.is_dir() {
            return None;
        }
    }
    None
}

/// Reads until `buffer` is full or the file ends.
fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while let Some(rest) = buffer.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match reader.read(rest) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// Whether both files hold the same bytes (`cmp -s`); a file that cannot be read is not the same.
fn same_content(first: &Path, second: &Path) -> bool {
    let (Ok(mut first), Ok(mut second)) = (File::open(first), File::open(second)) else {
        return false;
    };
    let (mut left, mut right) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let (Ok(left_count), Ok(right_count)) =
            (fill(&mut first, &mut left), fill(&mut second, &mut right))
        else {
            return false;
        };
        if left_count != right_count || left.get(..left_count) != right.get(..right_count) {
            return false;
        }
        if left_count == 0 {
            return true;
        }
    }
}

/// The result for each picked path, in the order given: what was restored below `target` against the live file of the same path.
pub fn compare(target: &Path, picked: &[String]) -> Vec<DrillRow> {
    picked
        .iter()
        .map(|path| {
            let Some((copy, size)) = restored(target, path) else {
                return DrillRow {
                    verdict: Verdict::Missing,
                    path: path.clone(),
                    size: None,
                };
            };
            let live = Path::new(path);
            let verdict = if !fs::metadata(live).is_ok_and(|meta| meta.is_file()) {
                Verdict::Gone
            } else if same_content(&copy, live) {
                Verdict::Identical
            } else {
                Verdict::Changed
            };
            DrillRow {
                verdict,
                path: path.clone(),
                size: Some(size),
            }
        })
        .collect()
}
