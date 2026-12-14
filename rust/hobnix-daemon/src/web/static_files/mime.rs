//! The Content-Type of a frontend file: Python's `mimetypes.guess_type` (suffix map, one case-sensitive encoding, the type by the lower
//! case extension) with `charset=utf-8` where `_static` of scripts/web-serve.py adds it (`text/*` and `image/svg+xml`). The table holds
//! the finished strings. The fixture `mime/python.tsv` (name, type, encoding) is `mimetypes.guess_type("/root/" + name)` of Python 3.13 over those names.

use std::path::Path;

/// The lower case extension (with the dot) and the finished Content-Type.
const TYPES: &[(&str, &str)] = &[
    (".avif", "image/avif"),
    (".bmp", "image/bmp"),
    (".css", "text/css; charset=utf-8"),
    (".csv", "text/csv; charset=utf-8"),
    (".eot", "application/vnd.ms-fontobject"),
    (".flac", "audio/flac"),
    (".gif", "image/gif"),
    (".gz", "application/gzip"),
    (".htm", "text/html; charset=utf-8"),
    (".html", "text/html; charset=utf-8"),
    (".ico", "image/vnd.microsoft.icon"),
    (".ics", "text/calendar; charset=utf-8"),
    (".jpe", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".jpg", "image/jpeg"),
    (".js", "text/javascript; charset=utf-8"),
    (".json", "application/json"),
    (".jsonld", "application/ld+json"),
    (".m4a", "audio/mp4"),
    (".markdown", "text/markdown; charset=utf-8"),
    (".md", "text/markdown; charset=utf-8"),
    (".mjs", "text/javascript; charset=utf-8"),
    (".mkv", "video/matroska"),
    (".mp3", "audio/mpeg"),
    (".mp4", "video/mp4"),
    (".oga", "audio/ogg"),
    (".ogg", "audio/ogg"),
    (".ogv", "video/ogg"),
    (".opus", "audio/ogg"),
    (".otf", "font/otf"),
    (".pdf", "application/pdf"),
    (".png", "image/png"),
    (".rtf", "application/rtf"),
    (".py", "text/x-python; charset=utf-8"),
    (".sh", "text/x-sh; charset=utf-8"),
    (".svg", "image/svg+xml; charset=utf-8"),
    (".tar", "application/x-tar"),
    (".toml", "application/toml"),
    (".tsv", "text/tab-separated-values; charset=utf-8"),
    (".ttf", "font/ttf"),
    (".txt", "text/plain; charset=utf-8"),
    (".wasm", "application/wasm"),
    (".wav", "audio/x-wav"),
    (".webm", "video/webm"),
    (".webmanifest", "application/manifest+json"),
    (".webp", "image/webp"),
    (".woff", "font/woff"),
    (".woff2", "font/woff2"),
    (".xml", "application/xml"),
    (".yaml", "application/yaml"),
    (".yml", "application/yaml"),
    (".zip", "application/zip"),
];

/// `suffix_map`: an extension (compared in lower case) that stands for two.
const SUFFIXES: [(&str, &str); 6] = [
    (".svgz", ".svg.gz"),
    (".tgz", ".tar.gz"),
    (".taz", ".tar.gz"),
    (".tz", ".tar.gz"),
    (".tbz2", ".tar.bz2"),
    (".txz", ".tar.xz"),
];

/// `encodings_map`: compared in the case given (`.GZ` is no encoding).
const ENCODINGS: [&str; 5] = [".gz", ".Z", ".bz2", ".xz", ".br"];

/// `posixpath.splitext` of a name without a slash: leading dots belong to the stem.
fn split_ext(name: &str) -> (String, String) {
    let at = name.rfind('.').filter(|&dot| {
        name.get(..dot)
            .is_some_and(|stem| stem.bytes().any(|byte| byte != b'.'))
    });
    match at.and_then(|dot| name.split_at_checked(dot)) {
        Some((stem, ext)) => (stem.to_owned(), ext.to_owned()),
        None => (name.to_owned(), String::new()),
    }
}

/// The type of `path` as `mimetypes.guess_type(path)[0]` gives it (plus the charset), else `application/octet-stream`.
pub(super) fn content_type(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut stem, mut ext) = split_ext(&name);
    while let Some((_, longer)) = SUFFIXES
        .iter()
        .find(|(short, _)| *short == ext.to_lowercase())
    {
        (stem, ext) = split_ext(&format!("{stem}{longer}"));
    }
    if ENCODINGS.contains(&ext.as_str()) {
        (_, ext) = split_ext(&stem);
    }
    let lower = ext.to_lowercase();
    TYPES
        .iter()
        .find(|(known, _)| *known == lower)
        .map_or("application/octet-stream", |(_, found)| found)
}

#[cfg(test)]
mod tests;
