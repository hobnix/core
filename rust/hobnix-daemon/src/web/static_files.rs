//! The frontend files: a port of `_static` in scripts/web-serve.py. The real path must stay inside the root; a missing file whose name
//! has a dot, or one under `assets/`, is a 404; any other path gets index.html (the app routes itself). The type is Python's
//! `mimetypes` table for the files a frontend build has, with `charset=utf-8` where web-serve.py adds it.

use regex::bytes::Regex;
use std::path::Path;
use std::sync::LazyLock;

/// What a path of the frontend gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    /// A file: its bytes, its type, whether it is an index.html (the meta goes in) and whether it lies under `assets/` (immutable).
    File {
        /// The bytes.
        data: Vec<u8>,
        /// The Content-Type.
        content_type: &'static str,
        /// The name is index.html.
        is_index: bool,
        /// Under `<root>/assets/`.
        is_asset: bool,
    },
    /// A missing file (`{"error": "not found"}`).
    Missing,
    /// No index.html in the root (`{"error": "the frontend is not built"}`).
    NotBuilt,
}

/// The extension (lower case, as `mimetypes` tries it second) and the Content-Type, charset included where `_static` adds it.
const TYPES: [(&str, &str); 27] = [
    ("avif", "image/avif"),
    ("css", "text/css; charset=utf-8"),
    ("csv", "text/csv; charset=utf-8"),
    ("gif", "image/gif"),
    ("htm", "text/html; charset=utf-8"),
    ("html", "text/html; charset=utf-8"),
    ("ico", "image/vnd.microsoft.icon"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript; charset=utf-8"),
    ("json", "application/json"),
    ("md", "text/markdown; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("svg", "image/svg+xml; charset=utf-8"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain; charset=utf-8"),
    ("wasm", "application/wasm"),
    ("webmanifest", "application/manifest+json"),
    ("webp", "image/webp"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("xml", "text/xml; charset=utf-8"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
];

/// The extensions `mimetypes` takes as an encoding in any case (`.Z` only upper case): the type is that of the name without it.
const ENCODINGS: [&str; 4] = ["gz", "bz2", "xz", "br"];

/// The type of `path` as `mimetypes.guess_type` gives it, else `application/octet-stream`.
fn content_type(path: &Path) -> &'static str {
    let mut name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    loop {
        let Some(ext) = Path::new(&name)
            .extension()
            .map(|ext| ext.to_string_lossy().into_owned())
        else {
            return "application/octet-stream";
        };
        let lower = ext.to_lowercase();
        if ext == "Z" || ENCODINGS.contains(&lower.as_str()) {
            name.truncate(name.len().saturating_sub(ext.len() + 1));
            continue;
        }
        return TYPES
            .iter()
            .find(|(known, _)| *known == lower)
            .map_or("application/octet-stream", |(_, found)| found);
    }
}

/// `urllib.parse.unquote`: `%XX` as bytes, the result as UTF-8 with U+FFFD for what is not.
pub(crate) fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok());
        match hex.filter(|pair| pair.bytes().all(|b| b.is_ascii_hexdigit())) {
            Some(pair) if byte == b'%' => {
                out.push(u8::from_str_radix(pair, 16).unwrap_or_default());
                at += 3;
            }
            _ => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What `root` gives for the URL path `path` (decoded with [`unquote`] already). Blocking: it reads the file.
pub(crate) fn find(root: &Path, path: &str) -> Found {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let wanted = path.trim_start_matches('/');
    let resolved = std::fs::canonicalize(root.join(wanted)).ok();
    let inside = resolved.filter(|full| full.starts_with(&root) && *full != root && full.is_file());
    let full = if let Some(file) = inside {
        file
    } else {
        let base = wanted.rsplit('/').next().unwrap_or_default();
        if base.contains('.') || wanted.starts_with("assets/") {
            return Found::Missing;
        }
        let index = root.join("index.html");
        if !index.is_file() {
            return Found::NotBuilt;
        }
        index
    };
    let Ok(data) = std::fs::read(&full) else {
        return Found::Missing;
    };
    Found::File {
        data,
        content_type: content_type(&full),
        is_index: full.file_name().is_some_and(|name| name == "index.html"),
        is_asset: full.starts_with(root.join("assets")) && full != root.join("assets"),
    }
}

/// `<meta name="hs-hello" content="" />` of the built index.html, as `_static` finds it.
static EMPTY_META: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?-u)<meta name="hs-hello" content=""\s*/?>"#).ok());

/// index.html with `tag` in place of the first empty meta.
pub(crate) fn with_meta(data: &[u8], tag: &str) -> Vec<u8> {
    match EMPTY_META.as_ref().and_then(|pattern| pattern.find(data)) {
        Some(found) => {
            let before = data.get(..found.start()).unwrap_or_default();
            let after = data.get(found.end()..).unwrap_or_default();
            [before, tag.as_bytes(), after].concat()
        }
        None => data.to_vec(),
    }
}

#[cfg(test)]
mod tests;
