//! The integration listing of the core: `hs pkg integrations [--only <name>] <available package names...>` prints one tab-separated
//! row per integration block (`package`, `integration`, `source`, `api_url`, `key_file`, `extras`, `key_header`); an empty field is `-`.
//! [`parse`] turns that text into typed rows. How the extension gets the text (runs `hs`, or reads a file the core wrote) is its business.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Secret;

/// One integration row. Also the shape of one entry of `init.integrations` (docs/api/ext-service-v1.schema.json): absent optional fields
/// are `None` or empty. Written the way the core writes it: `api_url` and `key_header` always (`null` when `None`), `key_file` only when set.
///
/// Not `#[non_exhaustive]` yet: extensions written for 0.13 build rows with a struct literal in their tests. Use [`Integration::new`] in
/// new code; adding the attribute breaks those literals and is still to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Integration {
    /// The provider package; names the credential `integration-<integration>-<package>`.
    pub package: String,
    /// The integration name (`media`).
    pub integration: String,
    /// Kind of the package (`recipe`, `extension`, ...).
    pub source: String,
    /// Where the API is (`http://127.0.0.1:8096`); `None` when the core could not resolve `{port}`.
    pub api_url: Option<String>,
    /// Never set in `init.integrations` (the core sends no key paths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
    /// The `k=v` pairs beyond the common fields.
    #[serde(default)]
    pub extras: BTreeMap<String, String>,
    /// Name of the HTTP header that carries the key (`X-Emby-Token`); `None` when the block names none.
    #[serde(default)]
    pub key_header: Option<String>,
}

impl Integration {
    /// A row of `package` for `integration` from a package of kind `source`, with no address, key file, extras or key header.
    pub fn new(
        package: impl Into<String>,
        integration: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Integration {
            package: package.into(),
            integration: integration.into(),
            source: source.into(),
            api_url: None,
            key_file: None,
            extras: BTreeMap::new(),
            key_header: None,
        }
    }

    /// Name of the systemd credential that holds the key of this row: `integration-<integration>-<package>`.
    pub fn credential_name(&self) -> String {
        format!("integration-{}-{}", self.integration, self.package)
    }

    /// The key of this row from `$CREDENTIALS_DIRECTORY` (see [`crate::credentials::credential_for`]); `None` when the process did not
    /// get one (not declared, the provider has no key, the vault is locked).
    pub fn credential(&self) -> Option<Secret> {
        crate::credentials::credential_for(&self.integration, &self.package)
    }
}

/// Rows of `hs pkg integrations`. Lines with fewer than 6 fields are skipped (the listing had 6 columns before `key_header` was added,
/// so a 6-field line is accepted with `key_header` `None`); blank lines too.
pub fn parse(text: &str) -> Vec<Integration> {
    let opt = |s: &str| (s != "-" && !s.is_empty()).then(|| s.to_string());
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let [
                package,
                integration,
                source,
                api_url,
                key_file,
                extras,
                rest @ ..,
            ] = f.as_slice()
            else {
                return None;
            };
            let extras = opt(extras)
                .map(|e| {
                    e.split(',')
                        .filter_map(|kv| kv.split_once('='))
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            Some(Integration {
                package: (*package).into(),
                integration: (*integration).into(),
                source: (*source).into(),
                api_url: opt(api_url),
                key_file: opt(key_file),
                extras,
                key_header: rest.first().and_then(|h| opt(h)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
        let t = "media-hub\tjellyfin\trecipe\thttp://127.0.0.1:8096\tjellyfin.key\ta=1,b=2\tX-Emby-Token\n\
                 media-hub\tplex\trecipe\t-\t-\t-\t-\n\nshort\tline\n\
                 old\tx\trecipe\thttp://h\t-\t-\n";
        let r = parse(t);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].key_header.as_deref(), Some("X-Emby-Token"));
        assert_eq!(r[0].extras["b"], "2");
        assert_eq!(r[1].api_url, None);
        assert!(r[1].extras.is_empty() && r[1].key_header.is_none());
        assert_eq!(r[2].key_header, None);
    }

    #[test]
    fn init_rows() {
        let j = r#"{"package":"jf","integration":"media","source":"recipe","api_url":"http://127.0.0.1:1","extras":{"a":"1"},"key_header":"X-Emby-Token"}"#;
        let full: Integration = serde_json::from_str(j).unwrap();
        assert_eq!(full.api_url.as_deref(), Some("http://127.0.0.1:1"));
        assert_eq!(full.extras["a"], "1");
        let bare: Integration = serde_json::from_str(
            r#"{"package":"p","integration":"i","source":"recipe","api_url":null}"#,
        )
        .unwrap();
        assert!(
            bare.api_url.is_none()
                && bare.extras.is_empty()
                && bare.key_file.is_none()
                && bare.key_header.is_none()
        );
    }
}
