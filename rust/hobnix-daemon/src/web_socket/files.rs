//! The files the browser fetches (#1433 step 5, `_poster` of scripts/web-serve.py): `GET /api/poster/<file>`, a picture the web interface drew
//! into `$HS_STATE_DIR/posters`. hobnixd checks the session, the name and that the real path stays in the folder, and answers the bytes as
//! base64 in one line. A file over [`MAX_BYTES`] is answered as if it were not there (the page's own 404); the pictures are small.

use super::auth::Signin;
use hobnix_core::api::socket::{FileOutcome, FileRequest, FileRoute};
use hobnix_core::pair::b64;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The state folder when `HS_STATE_DIR` is not set.
const STATE_DIR: &str = "/var/lib/hs";
/// The most bytes of a file: 700 KiB become about 934 KiB of base64, and a reply may hold 1 MiB.
pub const MAX_BYTES: u64 = 700 * 1024;
/// The longest name between `poster-` and `.png`.
const MAX_STEM: usize = 120;

/// Where the files are.
#[derive(Debug, Clone)]
pub struct Files {
    /// The folder of the posters (`HS_POSTER_DIR`).
    posters: PathBuf,
}

fn missing() -> FileOutcome {
    FileOutcome::Answer {
        code: 404,
        body: json!({ "error": "no such poster" }),
    }
}

/// True for `poster-[A-Za-z0-9._-]{1,120}.png` without `..` (the full match of the pattern of web-serve.py).
fn is_poster_name(name: &str) -> bool {
    let stem = name
        .strip_prefix("poster-")
        .and_then(|rest| rest.strip_suffix(".png"));
    stem.is_some_and(|stem| {
        (1..=MAX_STEM).contains(&stem.len())
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    }) && !name.contains("..")
}

impl Files {
    /// The folder from the environment through `var`.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Files {
        let state = var("HS_STATE_DIR")
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| STATE_DIR.to_owned());
        let posters = var("HS_POSTER_DIR")
            .filter(|dir| !dir.is_empty())
            .map_or_else(|| Path::new(&state).join("posters"), PathBuf::from);
        Files { posters }
    }

    /// The files of this installation.
    pub fn from_env() -> Files {
        Files::from_vars(|name| std::env::var(name).ok())
    }

    /// The answer to one request.
    pub fn answer(&self, signin: &Signin, request: &FileRequest) -> FileOutcome {
        if let Err(refusal) = signin.authenticate(&request.credential, &request.client, false) {
            return FileOutcome::Refused { refusal };
        }
        match &request.route {
            FileRoute::Poster { name } => self.poster(name),
        }
    }

    fn poster(&self, name: &str) -> FileOutcome {
        if !is_poster_name(name) {
            return missing();
        }
        let Ok(root) = self.posters.canonicalize() else {
            return missing();
        };
        let Ok(full) = root.join(name).canonicalize() else {
            return missing();
        };
        if !full.starts_with(&root) || !full.is_file() {
            return missing();
        }
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&full)
            .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes));
        if read.is_err() || bytes.len() as u64 > MAX_BYTES {
            return missing();
        }
        FileOutcome::File {
            content_type: "image/png".to_owned(),
            headers: vec![
                (
                    "Content-Disposition".to_owned(),
                    format!("inline; filename=\"{name}\""),
                ),
                (
                    "Cache-Control".to_owned(),
                    "private, max-age=300".to_owned(),
                ),
            ],
            data: b64(&bytes),
        }
    }
}

#[cfg(test)]
mod tests;
