//! How big a share is: the sizes measured overnight, else ZFS (`share_bytes` of backup.sh).

use super::ReadSettings;
use super::listing::read_limited;
use crate::Result;
use crate::system::Host;
use std::path::Path;

/// The second field of the first line of `share-sizes` whose first field is `path`, when it is only digits that fit.
fn measured(content: &[u8], path: &str) -> Option<u64> {
    let line = content
        .split(|byte| *byte == b'\n')
        .find(|line| line.split(|byte| *byte == b'\t').next() == Some(path.as_bytes()))?;
    let field = line.split(|byte| *byte == b'\t').nth(1)?;
    if field.is_empty() || !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(field).ok()?.parse().ok()
}

/// The ZFS dataset of a share folder: a fast share is a dataset whatever the layout of bulk is; on bulk only the `zfs` layout has
/// them. A path outside `<bulk>/` gives `bulk/` and the whole path, as backup.sh does (a share on another pool has no size today).
fn dataset(settings: &ReadSettings, path: &str) -> Result<Option<String>> {
    let fast = format!("{}/", settings.fast.display());
    if let Some(rest) = path.strip_prefix(&fast) {
        return Ok(Some(format!("fast/{rest}")));
    }
    let layout = read_limited(&settings.bulk_type_file)?;
    let is_zfs = layout.is_none_or(|bytes| without_final_newlines(&bytes) == b"zfs");
    if !is_zfs {
        return Ok(None);
    }
    let bulk = format!("{}/", settings.bulk.display());
    let rest = path.strip_prefix(&bulk).unwrap_or(path);
    Ok(Some(format!("bulk/{rest}")))
}

/// What a share folder uses; None when neither the list nor ZFS knows.
pub(super) fn share_bytes(
    host: &Host,
    settings: &ReadSettings,
    path: &Path,
) -> Result<Option<u64>> {
    let Some(text) = path.to_str() else {
        return Ok(None);
    };
    if let Some(content) = read_limited(&settings.state_dir.join("share-sizes"))?
        && let Some(count) = measured(&content, text)
    {
        return Ok(Some(count));
    }
    let Some(name) = dataset(settings, text)? else {
        return Ok(None);
    };
    Ok(host.zfs().used_bytes(&name).unwrap_or(None))
}

/// The bytes without the line ends at the end, as `$(cat file)` gives them.
fn without_final_newlines(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .rposition(|byte| *byte != b'\n')
        .map_or(0, |last| last.saturating_add(1));
    bytes.get(..end).unwrap_or_default()
}
