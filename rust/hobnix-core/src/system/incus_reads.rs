//! What Incus says about its profiles and the snapshots of an instance (ADR 0036 SA9; `--profiles` and `--snapshots` of scripts/manage-ct.sh).
//! Read only: `/1.0/profiles?recursion=1` and `/1.0/instances/<name>/snapshots?recursion=1` of the client's API.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::incus_query::IncusQuery;
use serde_json::Value;
use std::fmt;

/// The first network card of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileNic {
    /// The managed network it joins, if it names one.
    pub network: Option<String>,
    /// The bridge or parent device, if it names one.
    pub parent: Option<String>,
}

/// One profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    /// The name.
    pub name: String,
    /// The description, if it has one.
    pub description: Option<String>,
    /// The first network card, in the order Incus lists the devices; None when the profile has none.
    pub nic: Option<ProfileNic>,
}

/// What graphics card the server has, as the resources of Incus tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graphics {
    /// At least one card with the NVIDIA driver (the one the recipe helper passes into a container).
    Nvidia,
    /// Cards, none of them NVIDIA.
    Other,
    /// No card.
    None,
}

/// One snapshot of an instance.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// The name, with the name of the instance in front when Incus writes it so.
    pub name: String,
    /// When it was made, as Incus writes it (RFC 3339).
    pub created_at: String,
}

/// The profiles and snapshots of Incus.
pub trait IncusReads: fmt::Debug + Send + Sync {
    /// Read. Every profile in the order Incus lists them.
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started, `TimedOut`, `Exited` when it ends without success, `Unparsable` when its answer is
    /// not a list of profiles.
    fn profiles(&self) -> Result<Vec<Profile>, SystemError>;

    /// Read. The snapshots of the instance `name` in the order Incus lists them.
    ///
    /// # Errors
    /// As [`IncusReads::profiles`]; `Exited` also when the instance does not exist.
    fn snapshots(&self, name: &str) -> Result<Vec<Snapshot>, SystemError>;

    /// Read. The pool of the root disk of the default profile (where the disk of a new instance goes); None when it names none.
    ///
    /// # Errors
    /// `NotFound`, `TimedOut`, `Exited` or `Unparsable` as the client gives them.
    fn default_root_pool(&self) -> Result<Option<String>, SystemError>;

    /// Read. The graphics cards of the server; None when the answer does not say.
    ///
    /// # Errors
    /// The errors of [`default_root_pool`](Self::default_root_pool).
    fn graphics(&self) -> Result<Option<Graphics>, SystemError>;
}

/// The [`IncusReads`] of this machine: the client program.
#[derive(Debug)]
pub(crate) struct IncusReadTool {
    client: IncusQuery,
}

impl IncusReadTool {
    pub(crate) fn new(config: &Config) -> IncusReadTool {
        IncusReadTool {
            client: IncusQuery::new(config),
        }
    }

    /// The object the path answers.
    fn object(&self, path: &str) -> Result<Value, SystemError> {
        let bytes = self.client.run(path)?;
        serde_json::from_slice::<Value>(&bytes).map_err(|_unreadable| {
            SystemError::new(
                SystemName::Incus,
                "query",
                path,
                SystemErrorKind::Unparsable,
            )
        })
    }

    /// The list the path answers.
    fn list(&self, path: &str) -> Result<Vec<Value>, SystemError> {
        let bytes = self.client.run(path)?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Array(entries)) => Ok(entries),
            _ => Err(SystemError::new(
                SystemName::Incus,
                "query",
                path,
                SystemErrorKind::Unparsable,
            )),
        }
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

/// The first device of the entry that is a network card.
fn first_nic(entry: &Value) -> Option<ProfileNic> {
    let devices = entry.get("devices")?.as_object()?;
    devices
        .values()
        .find(|device| device.get("type").and_then(Value::as_str) == Some("nic"))
        .map(|device| ProfileNic {
            network: text(device.get("network")),
            parent: text(device.get("parent")),
        })
}

/// The cards of `/1.0/resources`.
fn graphics_of(resources: &Value) -> Option<Graphics> {
    let gpu = resources.get("gpu")?.as_object()?;
    let cards = gpu.get("cards").and_then(Value::as_array);
    let is_nvidia = |card: &Value| card.get("driver").and_then(Value::as_str) == Some("nvidia");
    Some(match cards {
        Some(cards) if cards.iter().any(is_nvidia) => Graphics::Nvidia,
        Some(cards) if !cards.is_empty() => Graphics::Other,
        _ => Graphics::None,
    })
}

impl IncusReads for IncusReadTool {
    fn default_root_pool(&self) -> Result<Option<String>, SystemError> {
        let profile = self.object("/1.0/profiles/default")?;
        Ok(profile
            .get("devices")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(_, device)| device)
            .filter(|device| {
                device.get("type").and_then(Value::as_str) == Some("disk")
                    && device.get("path").and_then(Value::as_str) == Some("/")
            })
            .find_map(|device| text(device.get("pool"))))
    }

    fn graphics(&self) -> Result<Option<Graphics>, SystemError> {
        Ok(graphics_of(&self.object("/1.0/resources")?))
    }

    fn profiles(&self) -> Result<Vec<Profile>, SystemError> {
        Ok(self
            .list("/1.0/profiles?recursion=1")?
            .iter()
            .map(|entry| Profile {
                name: text(entry.get("name")).unwrap_or_default(),
                description: text(entry.get("description")),
                nic: first_nic(entry),
            })
            .collect())
    }

    fn snapshots(&self, name: &str) -> Result<Vec<Snapshot>, SystemError> {
        Ok(self
            .list(&format!("/1.0/instances/{name}/snapshots?recursion=1"))?
            .iter()
            .map(|entry| Snapshot {
                name: text(entry.get("name")).unwrap_or_default(),
                created_at: text(entry.get("created_at")).unwrap_or_default(),
            })
            .collect())
    }
}
