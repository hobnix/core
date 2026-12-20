//! A fake of the machine file and the login of this session: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::error::SystemErrorKind;
use crate::system::error::SystemName;
use crate::system::machine::Machine;
use crate::system::machine::edit;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`Machine`].
#[derive(Debug, Clone, Default)]
pub struct FakeMachine {
    /// The `sshKeys` list; None is a file without one.
    pub ssh_keys: Option<Vec<String>>,
    /// The fingerprint of each key line; a line that is not in it has none (as `ssh-keygen` refuses it).
    pub fingerprints: BTreeMap<String, String>,
    /// True when `ssh-keygen` is there.
    pub has_key_tool: bool,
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
    /// The text of `last-rebuild-seconds`; None is no file.
    pub seconds: Option<String>,
    /// The text of `machine.toml.example`; None is none.
    pub example: Option<String>,
    /// The first line of the file of the admin account; None is none.
    pub admin_user: Option<String>,
    /// The text of the file `siteName` is written to; None is none.
    pub site_name: Option<String>,
    /// The names of the time zones.
    pub zones: Vec<String>,
    /// The text of the file after a change; clones share it, so a test sees what a change wrote. [`Machine::current_text`] gives it once it is there.
    pub written: Arc<Mutex<Option<String>>>,
    /// The copies the changes made, as `<tag>` in the order of the changes.
    pub copies: Arc<Mutex<Vec<String>>>,
}

impl Machine for FakeMachine {
    fn ssh_keys(&self) -> Result<Option<Vec<String>>, SystemError> {
        Ok(self.ssh_keys.clone())
    }

    fn fingerprint(&self, key_line: &str) -> Result<Option<String>, SystemError> {
        if !self.has_key_tool {
            return Ok(None);
        }
        Ok(self.fingerprints.get(key_line).cloned())
    }

    fn has_key_tool(&self) -> bool {
        self.has_key_tool
    }

    fn file_path(&self) -> String {
        "machine.toml".to_string()
    }

    fn session_fingerprint(&self) -> Result<Option<String>, SystemError> {
        Ok(self.session.clone())
    }

    fn current_text(&self) -> Result<Option<String>, SystemError> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(written.clone().or_else(|| self.current.clone()))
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

    fn rebuild_seconds(&self) -> Result<Option<String>, SystemError> {
        Ok(self.seconds.clone())
    }

    fn example_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.example.clone())
    }

    fn replace_file(&self, tag: &str, text: &str) -> Result<(), SystemError> {
        self.change(tag, |_| Ok(Some(text.to_string())))
    }

    fn admin_user(&self) -> Result<String, SystemError> {
        Ok(self
            .admin_user
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "adminuser".to_string()))
    }

    fn site_name_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.site_name.clone())
    }

    fn time_zone_exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(!name.starts_with('/')
            && !name.contains("..")
            && self.zones.iter().any(|zone| zone == name))
    }

    fn set_value(&self, key: &str, raw: &str, tag: &str) -> Result<(), SystemError> {
        self.change(tag, |text| edit::set_text(text, key, raw).map(Some))
    }

    fn keep_copy(&self, tag: &str, _text: &str) -> Result<(), SystemError> {
        self.copies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("kept {tag}"));
        Ok(())
    }

    fn put_back(&self, text: &str) -> Result<(), SystemError> {
        *self.written.lock().unwrap_or_else(PoisonError::into_inner) = Some(text.to_string());
        Ok(())
    }

    fn unset_value(&self, key: &str, tag: &str) -> Result<(), SystemError> {
        self.change(tag, |text| edit::unset_text(text, key))
    }
}

impl FakeMachine {
    fn change(
        &self,
        tag: &str,
        edit: impl FnOnce(&str) -> Result<Option<String>, edit::EditError>,
    ) -> Result<(), SystemError> {
        let refused = |error: edit::EditError| {
            SystemError::new(
                SystemName::Machine,
                "edit",
                "machine.toml",
                SystemErrorKind::Refused,
            )
            .because(error)
        };
        let Some(text) = self.current_text()? else {
            return Err(SystemError::new(
                SystemName::Machine,
                "read",
                "machine.toml",
                SystemErrorKind::NotFound,
            ));
        };
        if let Some(edited) = edit(&text).map_err(refused)? {
            *self.written.lock().unwrap_or_else(PoisonError::into_inner) = Some(edited);
            self.copies
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(tag.to_string());
        }
        Ok(())
    }
}
