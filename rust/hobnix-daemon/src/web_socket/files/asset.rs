//! The pictures of packages (`_pkg_asset` and `pkg_asset` of scripts/web-serve.py): `GET /api/pkg/asset/<repo>/<name>/<file>`, the svg icon or
//! a screenshot that `hs sys pkg asset` prints. The bytes come from a repository and are not trusted: the names are checked, the size is
//! capped, the type comes from the name and must agree with the first bytes, and the answer carries its own sandboxing policy.

use hobnix_core::system::Host;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The most bytes of a picture (`PKG_ASSET_MAX`).
const MAX_BYTES: usize = 300 * 1024;
/// How long a picture is kept: a page of cards asks for every icon at once.
const KEEP: Duration = Duration::from_mins(5);
/// The most pictures kept.
const KEPT: usize = 200;
/// The policy of an svg opened on its own: it runs nothing.
pub(super) const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// One picture: when it was read, its type and its bytes.
type Picture = (Instant, &'static str, Vec<u8>);

/// What the asset route keeps.
#[derive(Debug, Default)]
pub(super) struct Assets {
    kept: Mutex<HashMap<(String, String, String), Picture>>,
}

/// True for `^[a-z][a-z0-9-]{0,40}$`: a repository and a package (`PKG_REPO`, `PKG_NAME`).
pub(super) fn is_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && text.len() <= 41
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// True for a file of a package (`PKG_ASSET`): up to four names of up to 80 characters joined by `/`, the last one ending in `.svg`,
/// `.png` or `.webp`.
pub(super) fn is_file(text: &str) -> bool {
    let Some(path) = [".svg", ".png", ".webp"]
        .iter()
        .find_map(|end| text.strip_suffix(end))
    else {
        return false;
    };
    let names: Vec<&str> = path.split('/').collect();
    (1..=4).contains(&names.len())
        && names.iter().all(|name| {
            let mut bytes = name.bytes();
            (1..=80).contains(&name.len())
                && bytes.next().is_some_and(|first| {
                    first.is_ascii_alphanumeric() || matches!(first, b'_' | b'-')
                })
                && bytes
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        })
}

/// The type a picture has when its first bytes agree with its name (`pkg_asset_type`); None for any other.
pub(super) fn picture_type(file: &str, data: &[u8]) -> Option<&'static str> {
    match file.rsplit_once('.').map(|(_, extension)| extension) {
        Some("png") => data
            .starts_with(b"\x89PNG\r\n\x1a\n")
            .then_some("image/png"),
        Some("webp") => {
            let riff = data.get(..4) == Some(b"RIFF".as_slice());
            (riff && data.get(8..12) == Some(b"WEBP".as_slice())).then_some("image/webp")
        }
        Some("svg") => {
            let start: Vec<u8> = data
                .iter()
                .copied()
                .skip_while(|byte| {
                    matches!(byte, 0xef | 0xbb | 0xbf | b' ' | b'\t' | b'\r' | b'\n')
                })
                .take(5)
                .map(|byte| byte.to_ascii_lowercase())
                .collect();
            (start.starts_with(b"<svg") || start.starts_with(b"<?xml")).then_some("image/svg+xml")
        }
        _ => None,
    }
}

impl Assets {
    fn kept(&self) -> MutexGuard<'_, HashMap<(String, String, String), Picture>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The type and the bytes of a picture of a package, from the memory or from `hs sys pkg asset`; None when it is refused, too big or
    /// not the picture its name says. The names are checked by the caller.
    pub(super) fn get(
        &self,
        host: &Host,
        actor: &str,
        key: (&str, &str, &str),
    ) -> Option<(&'static str, Vec<u8>)> {
        let (repo, name, file) = key;
        let owned = (repo.to_owned(), name.to_owned(), file.to_owned());
        if let Some((read, kind, bytes)) = self.kept().get(&owned)
            && read.elapsed() < KEEP
        {
            return Some((kind, bytes.clone()));
        }
        let argv: Vec<String> = ["pkg", "asset", name, file, "--repo", repo]
            .iter()
            .map(|word| (*word).to_owned())
            .collect();
        let bytes = host.scripts().sys_bytes(&argv, actor, MAX_BYTES)?;
        let kind = picture_type(file, &bytes)?;
        let mut kept = self.kept();
        if kept.len() >= KEPT
            && let Some(oldest) = kept
                .iter()
                .min_by_key(|(_, (read, ..))| *read)
                .map(|(oldest_key, _)| oldest_key.clone())
        {
            kept.remove(&oldest);
        }
        kept.insert(owned, (Instant::now(), kind, bytes.clone()));
        Some((kind, bytes))
    }
}
