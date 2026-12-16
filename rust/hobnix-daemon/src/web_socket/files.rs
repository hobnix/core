//! The files the browser fetches (#1433 steps 5 and 6, `_poster` and `_docs` of scripts/web-serve.py): `GET /api/poster/<file>`, a picture the
//! web interface drew into `$HS_STATE_DIR/posters`, and `GET /api/docs/...`, the guides that `hs docs build` writes. hobnixd checks the
//! session, the names and that the real path stays in the folder, and answers the bytes as base64 in one line. A file over [`MAX_BYTES`] is
//! answered as if it were not there (the page's own 404); the pictures and the guides are small.

mod asset;
mod docs;

use super::auth::Signin;
use super::auth::features::FeatureSettings;
use super::page::PagePlaces;
use hobnix_core::api::socket::{FileOutcome, FileRequest, FileRoute};
use hobnix_core::pair::b64;
use hobnix_core::system::Host;
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The state folder when `HS_STATE_DIR` is not set.
const STATE_DIR: &str = "/var/lib/hs";
/// The most bytes of a file: 700 KiB become about 934 KiB of base64, and a reply may hold 1 MiB.
pub const MAX_BYTES: u64 = 700 * 1024;
/// The longest name between `poster-` and `.png`.
const MAX_STEM: usize = 120;

/// Where the files are.
#[derive(Debug)]
pub struct Files {
    /// The folder of the posters (`HS_POSTER_DIR`).
    posters: PathBuf,
    /// The folder of the guides (`HS_DOCS_OUT`).
    docs: PathBuf,
    features: FeatureSettings,
    page: PagePlaces,
    /// Where `hs sys pkg asset` runs.
    host: Host,
    assets: asset::Assets,
}

fn answer(code: u16, error: &str) -> FileOutcome {
    FileOutcome::Answer {
        code,
        body: json!({ "error": error }),
    }
}

fn missing() -> FileOutcome {
    answer(404, "no such poster")
}

/// The bytes of `relative` under `root` when the real path stays inside it, is a regular file and fits [`MAX_BYTES`].
fn read_under(root: &Path, relative: &str) -> Option<Vec<u8>> {
    let root = root.canonicalize().ok()?;
    let full = root.join(relative).canonicalize().ok()?;
    if !full.starts_with(&root) || !full.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&full)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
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

/// A file answer with the type and the extra headers.
fn file(content_type: &str, headers: &[(&str, &str)], bytes: &[u8]) -> FileOutcome {
    FileOutcome::File {
        content_type: content_type.to_owned(),
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        data: b64(bytes),
    }
}

impl Files {
    /// The folders from the environment through `var`, and the places that tell which capabilities are on.
    pub fn from_vars(
        var: impl Fn(&str) -> Option<String>,
        features: FeatureSettings,
        page: PagePlaces,
        host: Host,
    ) -> Files {
        let state = var("HS_STATE_DIR")
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| STATE_DIR.to_owned());
        let place = |name: &str, leaf: &str| {
            var(name)
                .filter(|dir| !dir.is_empty())
                .map_or_else(|| Path::new(&state).join(leaf), PathBuf::from)
        };
        Files {
            posters: place("HS_POSTER_DIR", "posters"),
            docs: place("HS_DOCS_OUT", "docs-site"),
            features,
            page,
            host,
            assets: asset::Assets::default(),
        }
    }

    /// The files of this installation.
    pub fn from_env(page: PagePlaces, host: Host) -> Files {
        let var = |name: &str| std::env::var(name).ok();
        Files::from_vars(var, FeatureSettings::from_vars(var), page, host)
    }

    /// The answer to one request.
    pub fn answer(&self, signin: &Signin, request: &FileRequest) -> FileOutcome {
        let principal = match signin.authenticate(&request.credential, &request.client, false) {
            Ok(principal) => principal,
            Err(refusal) => return FileOutcome::Refused { refusal },
        };
        match &request.route {
            FileRoute::Poster { name } => self.poster(name),
            FileRoute::PkgAsset {
                repo,
                name,
                picture,
            } => {
                if !(asset::is_name(repo) && asset::is_name(name) && asset::is_file(picture)) {
                    return answer(404, "no such picture");
                }
                if let Err(refusal) =
                    signin.allowed(&principal, &["pkg", "asset", name, picture], false, &[])
                {
                    return FileOutcome::Refused { refusal };
                }
                self.picture(&principal.actor(), (repo, name, picture))
            }
            guide @ (FileRoute::DocsIndex
            | FileRoute::DocsPage { .. }
            | FileRoute::DocsSearch { .. }
            | FileRoute::DocsUnknown) => {
                let on = self.features.capabilities(&self.page);
                if on.iter().any(|name| name == "docs") {
                    self.guide(guide)
                } else {
                    answer(404, "the documentation page is switched off")
                }
            }
        }
    }

    fn poster(&self, name: &str) -> FileOutcome {
        match is_poster_name(name)
            .then(|| read_under(&self.posters, name))
            .flatten()
        {
            Some(bytes) => file(
                "image/png",
                &[
                    (
                        "Content-Disposition",
                        &format!("inline; filename=\"{name}\""),
                    ),
                    ("Cache-Control", "private, max-age=300"),
                ],
                &bytes,
            ),
            None => missing(),
        }
    }

    /// A picture of a package, from the memory or from `hs sys pkg asset`.
    fn picture(&self, actor: &str, key: (&str, &str, &str)) -> FileOutcome {
        let Some((kind, bytes)) = self.assets.get(&self.host, actor, key) else {
            return answer(404, "no such picture");
        };
        let leaf = key.2.rsplit('/').next().unwrap_or_default();
        file(
            kind,
            &[
                ("Content-Security-Policy", asset::POLICY),
                (
                    "Content-Disposition",
                    &format!("inline; filename=\"{leaf}\""),
                ),
            ],
            &bytes,
        )
    }

    /// The guides: the index, one page, a search. The capability is checked.
    fn guide(&self, route: &FileRoute) -> FileOutcome {
        let no_cache = [("Cache-Control", "no-cache")];
        match route {
            FileRoute::DocsIndex => read_under(&self.docs, "index.json").map_or_else(
                || FileOutcome::Answer {
                    code: 404,
                    body: json!({ "error": "not built", "hint": "hs docs build" }),
                },
                |bytes| file("application/json", &no_cache, &bytes),
            ),
            FileRoute::DocsPage { lang, slug } if docs::is_lang(lang) && docs::is_slug(slug) => {
                read_under(&self.docs, &format!("{lang}/{slug}.md")).map_or_else(
                    || answer(404, "no such page"),
                    |bytes| file("text/markdown; charset=utf-8", &no_cache, &bytes),
                )
            }
            FileRoute::DocsSearch { text, lang } => {
                let lang = if docs::is_lang(lang) { lang } else { "" };
                FileOutcome::Answer {
                    code: 200,
                    body: json!({ "hits": Value::Array(docs::search(&self.docs, text, lang)) }),
                }
            }
            FileRoute::DocsPage { .. }
            | FileRoute::DocsUnknown
            | FileRoute::Poster { .. }
            | FileRoute::PkgAsset { .. } => answer(404, "unknown"),
        }
    }
}

#[cfg(test)]
mod tests;
