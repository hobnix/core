//! The key of an integration and the package's own secrets, read from the folder `$CREDENTIALS_DIRECTORY` names (systemd credentials, or
//! the core's private folder of a command), never from argv or the environment.
use std::path::{Path, PathBuf};

use crate::Secret;

/// The key that the provider package `provider` holds for the integration `name` (declared as `integration:<name>` in `permissions`).
///
/// The core hands a confined service one systemd credential per provider, `integration-<name>-<provider>`, read here from
/// `$CREDENTIALS_DIRECTORY`. The provider is the `package` column of `hs pkg integrations` (or
/// [`crate::integrations::Integration::credential`]). Trailing whitespace is cut. `None` when there is no such credential (not declared,
/// the provider has no key, the key is locked or missing) or a name is not `[a-z0-9-]+`.
pub fn credential_for(name: &str, provider: &str) -> Option<Secret> {
    credential_in(&credentials_dir()?, name, provider)
}

/// The package's own secret `name` (`[[secret]]` in package.toml, ADR 0057): the file `secret-<name>` in `$CREDENTIALS_DIRECTORY`,
/// unchanged (a `text` secret keeps its final newline). `None` when it is missing or locked (`request.secrets` says which), when it is
/// not UTF-8, or when the name is not one.
pub fn secret(name: &str) -> Option<Secret> {
    secret_in(&credentials_dir()?, name)
}

/// [`secret`] from the folder `dir`.
pub(crate) fn secret_in(dir: &Path, name: &str) -> Option<Secret> {
    let starts_well = name.starts_with(|first: char| first.is_ascii_lowercase());
    let fits = name
        .chars()
        .all(|character| matches!(character, 'a'..='z' | '0'..='9' | '_' | '-'));
    if !starts_well || !fits {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(format!("secret-{name}"))).ok()?;
    Some(Secret::new(text))
}

/// `$CREDENTIALS_DIRECTORY`, read where a credential is asked for (the tests pass a folder to [`credential_in`] instead).
fn credentials_dir() -> Option<PathBuf> {
    std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from)
}

fn valid_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| matches!(character, 'a'..='z' | '0'..='9' | '-'))
}

/// [`credential_for`] from the folder `dir`.
pub(crate) fn credential_in(dir: &Path, name: &str, provider: &str) -> Option<Secret> {
    if !valid_name(name) || !valid_name(provider) {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(format!("integration-{name}-{provider}"))).ok()?;
    Some(Secret::new(text.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::{Integration, parse};

    #[test]
    fn a_secret_is_the_file_of_its_name_unchanged() {
        let dir = std::env::temp_dir().join(format!("hs-pkg-secret-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("secret-app_key"), "line one\nline two\n").unwrap();
        let read = |name: &str| secret_in(&dir, name).map(|secret| secret.expose().to_owned());

        assert_eq!(read("app_key").as_deref(), Some("line one\nline two\n"));
        assert!(read("other").is_none());
        assert!(read("../app_key").is_none());
        assert!(read("").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One credential per provider (hobnix/core#1135): each row reads only its own file. The folder is passed in, the environment of the
    /// test process is not changed (tests/ext-sdk-rust.sh covers `$CREDENTIALS_DIRECTORY` end to end).
    #[test]
    fn one_credential_per_provider() {
        let dir = std::env::temp_dir().join(format!("hs-pkg-cred-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("integration-media-jellyfin"), "JELLY\n").unwrap();
        std::fs::write(dir.join("integration-media-radarr"), "RADAR \n").unwrap();
        let read = |name: &str, provider: &str| {
            credential_in(&dir, name, provider).map(|secret| secret.expose().to_owned())
        };

        assert_eq!(read("media", "jellyfin").as_deref(), Some("JELLY"));
        assert_eq!(read("media", "radarr").as_deref(), Some("RADAR"));
        assert!(read("media", "sonarr").is_none());
        assert!(read("media", "../jellyfin").is_none());
        assert!(read("", "jellyfin").is_none());

        let rows = parse(
            "radarr\tmedia\trecipe\thttp://x\t/k\t-\tX-Api-Key\nsonarr\tmedia\trecipe\t-\t-\t-\t-\n",
        );
        assert_eq!(rows[0].credential_name(), "integration-media-radarr");
        let of = |row: &Integration| read(&row.integration, &row.package);
        assert_eq!(of(&rows[0]).as_deref(), Some("RADAR"));
        assert!(of(&rows[1]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
