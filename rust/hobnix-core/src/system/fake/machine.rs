//! A fake of the machine file and the login of this session: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::machine::Machine;
use std::collections::BTreeMap;

/// The fake [`Machine`].
#[derive(Debug, Clone, Default)]
pub struct FakeMachine {
    /// The `sshKeys` list; None is a file without one.
    pub ssh_keys: Option<Vec<String>>,
    /// The fingerprint of each key line; a line that is not in it has none (as `ssh-keygen` refuses it).
    pub fingerprints: BTreeMap<String, String>,
    /// The fingerprint of the key this session logged in with.
    pub session: Option<String>,
    /// The text of `machine.toml`; None is a file that is not there.
    pub current: Option<String>,
    /// The text of the copy `hs rebuild` keeps; None is no copy yet.
    pub built: Option<String>,
    /// The text of `config/items.gen.json`; None is no file.
    pub items: Option<String>,
    /// The text of `schema.overlay.json`; None is no file.
    pub overlay: Option<String>,
    /// The values of the stamp of the last rebuild, by key.
    pub stamp: BTreeMap<String, String>,
}

impl Machine for FakeMachine {
    fn ssh_keys(&self) -> Result<Option<Vec<String>>, SystemError> {
        Ok(self.ssh_keys.clone())
    }

    fn fingerprint(&self, key_line: &str) -> Result<Option<String>, SystemError> {
        Ok(self.fingerprints.get(key_line).cloned())
    }

    fn session_fingerprint(&self) -> Result<Option<String>, SystemError> {
        Ok(self.session.clone())
    }

    fn current_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.current.clone())
    }

    fn built_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.built.clone())
    }

    fn items_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.items.clone())
    }

    fn overlay_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.overlay.clone())
    }

    fn rebuild_stamp(&self, key: &str) -> Result<Option<String>, SystemError> {
        Ok(self.stamp.get(key).cloned())
    }
}
