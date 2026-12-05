//! The file of the API tokens, `api-tokens.json`, and its one writer (#1430 step 2, ADR 0037 rule 13, ADR 0039 D4). The only file IO of
//! [`crate::auth`]. Every change takes `flock` on `api-tokens.json.lock`, reads, changes, writes a temporary file of mode 0600 in the same
//! folder and renames it: a failed write leaves the old file. Python's `token_store.Store` reads the same file, so its keys and types stay;
//! every row written carries `"scopes": []`, older rows too once the file is written again.

use super::token::{ApiToken, TokenRecord, check_request, is_token, token_hash, token_id};
use crate::pair::Random;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const SECONDS_A_DAY: i64 = 86_400;
/// A token file is a few hundred bytes a token; one larger than this is not read.
const FILE_LIMIT: u64 = 16 * 1024 * 1024;

/// What the file holds.
#[derive(Debug, Serialize, Deserialize)]
struct TokenFile {
    #[serde(default)]
    tokens: Vec<serde_json::Value>,
}

/// What a new token is asked for, as `token_store.py create` takes it.
#[derive(Debug, Clone, Copy)]
pub struct NewToken<'a> {
    /// The name its owner gives it.
    pub name: &'a str,
    /// The person it belongs to.
    pub owner: &'a str,
    /// `domain` or `local`.
    pub realm: &'a str,
    /// The role word.
    pub role: &'a str,
    /// How many days it lives.
    pub days: i64,
    /// The role of whoever asks: the token never has more.
    pub cap: Option<&'a str>,
}

/// A token that was just made: the token itself (shown once) and its row.
#[derive(Debug)]
pub struct Created {
    /// The whole token; its `Debug` shows no secret.
    pub token: ApiToken,
    /// The row as it is in the file.
    pub record: TokenRecord,
}

/// The token file at one path.
#[derive(Debug, Clone)]
pub struct TokenStore {
    path: PathBuf,
}

fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut text: OsString = path.as_os_str().to_os_string();
    text.push(ending);
    PathBuf::from(text)
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl TokenStore {
    /// The store in the file `path`, which need not exist yet.
    pub fn new(path: impl Into<PathBuf>) -> TokenStore {
        TokenStore { path: path.into() }
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The rows of the file. A file that is missing or cannot be read has none (as `token_store.py`); a row that is not a token row is
    /// left out.
    pub fn rows(&self) -> Vec<TokenRecord> {
        let Some(file) = self.read_file() else {
            return Vec::new();
        };
        file.tokens
            .into_iter()
            .filter_map(|row| serde_json::from_value::<TokenRecord>(row).ok())
            .filter(|row| valid_hash(&row.hash))
            .collect()
    }

    fn read_file(&self) -> Option<TokenFile> {
        let mut text = String::new();
        File::open(&self.path)
            .ok()?
            .take(FILE_LIMIT)
            .read_to_string(&mut text)
            .ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The row named `name`, the first one if there were more.
    pub fn by_name(&self, name: &str) -> Option<TokenRecord> {
        self.rows().into_iter().find(|row| row.name == name)
    }

    /// The row of `token` in any state, or None. Every row's hash is compared, in constant time.
    pub fn find(&self, token: &str) -> Option<TokenRecord> {
        if !is_token(token) {
            return None;
        }
        let hash = token_hash(token);
        self.rows().into_iter().fold(None, |hit, row| {
            if super::same_secret(&row.hash, &hash) {
                Some(row)
            } else {
                hit
            }
        })
    }

    /// Whether `create` would make this token; writes nothing.
    ///
    /// # Errors
    /// `Refused` with the sentence of `token_store.py`.
    pub fn check(&self, request: &NewToken<'_>) -> Result<()> {
        check_new(request, &self.rows())
    }

    /// Makes a token and adds its row, under the lock.
    ///
    /// # Errors
    /// `Refused` with the sentence of `token_store.py`; `Failed` when the random source, the lock or the write fails (no token then).
    pub fn create(
        &self,
        request: &NewToken<'_>,
        now: i64,
        random: &mut dyn Random,
    ) -> Result<Created> {
        let _lock = self.lock()?;
        let mut rows = self.rows();
        check_new(request, &rows)?;
        let token = ApiToken::generate(random)?;
        let record = TokenRecord {
            id: token_id(token.expose()).to_owned(),
            name: request.name.to_owned(),
            owner: request.owner.to_owned(),
            realm: request.realm.to_owned(),
            role: request.role.to_owned(),
            hash: token_hash(token.expose()),
            created: now,
            expires: request
                .days
                .checked_mul(SECONDS_A_DAY)
                .and_then(|life| now.checked_add(life))
                .ok_or_else(|| Error::failed("the clock is out of range"))?,
            scopes: Vec::new(),
        };
        if rows.iter().any(|row| row.id == record.id) {
            // 1 in 2^48: never in practice
            return Err(Error::refused("Try again (the new token's id was taken)."));
        }
        rows.push(record.clone());
        self.write(&rows)?;
        Ok(Created { token, record })
    }

    /// Removes the token named `name` (only one of `owner` when given), under the lock.
    ///
    /// # Errors
    /// `Failed` when the lock or the write fails.
    pub fn revoke(&self, name: &str, owner: Option<&str>) -> Result<bool> {
        let _lock = self.lock()?;
        let rows = self.rows();
        let count = rows.len();
        let keep: Vec<TokenRecord> = rows
            .into_iter()
            .filter(|row| !(row.name == name && owner.is_none_or(|who| row.owner == who)))
            .collect();
        if keep.len() == count {
            return Ok(false);
        }
        self.write(&keep)?;
        Ok(true)
    }

    fn lock(&self) -> Result<File> {
        if let Some(folder) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(folder).map_err(|error| {
                Error::failed("cannot make the folder of the token file").because(error)
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(with_ending(&self.path, ".lock"))
            .map_err(|error| {
                Error::failed("cannot open the lock of the token file").because(error)
            })?;
        file.lock()
            .map_err(|error| Error::failed("cannot lock the token file").because(error))?;
        Ok(file)
    }

    /// Writes all rows: a temporary file of mode 0600 (set before the first byte), then a rename. Called with the lock held.
    fn write(&self, rows: &[TokenRecord]) -> Result<()> {
        let tokens = rows
            .iter()
            .map(serde_json::to_value)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::failed("cannot write the token file").because(error))?;
        let text = serde_json::to_string(&TokenFile { tokens })
            .map_err(|error| Error::failed("cannot write the token file").because(error))?;
        let temporary = self.temporary_path();
        // a file left by a write that broke off: the lock is ours, nobody else writes it
        if fs::remove_file(&temporary).is_err() {
            // most often there is none
        }
        let written = write_private(&temporary, text.as_bytes())
            .and_then(|()| fs::rename(&temporary, &self.path));
        if written.is_err() && fs::remove_file(&temporary).is_err() {
            // the error of the write is the one to report
        }
        written.map_err(|error| Error::failed("cannot write the token file").because(error))
    }

    /// `.api-tokens.json.tmp` beside the file.
    fn temporary_path(&self) -> PathBuf {
        let mut name = OsString::from(".");
        name.push(self.path.file_name().unwrap_or_default());
        name.push(".tmp");
        self.path.with_file_name(name)
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn check_new(request: &NewToken<'_>, rows: &[TokenRecord]) -> Result<()> {
    check_request(
        request.name,
        request.owner,
        request.realm,
        request.role,
        request.days,
        request.cap,
    )
    .map_err(Error::refused)?;
    if rows.iter().any(|row| row.name == request.name) {
        return Err(Error::refused("There is a token with this name already."));
    }
    Ok(())
}

/// The list line of a row: id, name, owner, realm, role, created, expires, state (`active` or `expired` at `now`), tab separated.
pub fn list_line(row: &TokenRecord, now: i64) -> String {
    let state = if row.expires <= now {
        "expired"
    } else {
        "active"
    };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{state}",
        row.id, row.name, row.owner, row.realm, row.role, row.created, row.expires
    )
}

#[cfg(test)]
mod tests;
