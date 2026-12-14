//! Incus JSON to pools, custom volumes and the instances they are attached to.

use super::host::VolumeHost;
use crate::{Error, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Content type of a custom volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// Printed as `filesystem`: a file system volume.
    Filesystem,
    /// Printed as `block`: a raw block volume.
    Block,
    /// Printed as `iso`: an ISO image volume.
    Iso,
}

impl Content {
    /// The word this content type prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Content::Filesystem => "filesystem",
            Content::Block => "block",
            Content::Iso => "iso",
        }
    }

    fn parse(text: &str) -> Content {
        match text {
            "block" => Content::Block,
            "iso" => Content::Iso,
            _ => Content::Filesystem,
        }
    }
}

/// A storage pool: how its snapshots can be mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pool {
    pub name: String,
    pub driver: String,
    /// `zfs.pool_name`, else `source`: the dataset the pool lives in.
    pub dataset: Option<String>,
}

/// A custom volume with the instances it is attached to (any, sorted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Volume {
    pub pool: String,
    pub name: String,
    pub content: Content,
    pub instances: Vec<String>,
}

impl Volume {
    pub(super) fn id(&self) -> String {
        format!("{}/{}", self.pool, self.name)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Inventory {
    pub pools: Vec<Pool>,
    pub volumes: Vec<Volume>,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// The part of a `used_by` URL after `prefix`, up to the next `/` or `?`, when the project is the default one.
fn named<'a>(url: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = url.strip_prefix(prefix)?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let in_default = query
        .split('&')
        .filter_map(|kv| kv.strip_prefix("project="))
        .all(|project| project == "default");
    let name = path.split('/').next().unwrap_or_default();
    (in_default && !name.is_empty()).then_some(name)
}

/// `/1.0/instances/<name>[/...][?project=<p>]` to `<name>` (default project only).
pub(super) fn instance_of(url: &str) -> Option<&str> {
    named(url, "/1.0/instances/")
}

/// `/1.0/profiles/<p>` to `<p>` (default project only).
pub(super) fn profile_of(url: &str) -> Option<&str> {
    named(url, "/1.0/profiles/")
}

fn pool_of(host: &dyn VolumeHost, name: &str) -> Result<Pool> {
    let info = host.incus_query(&format!("/1.0/storage-pools/{name}"))?;
    let config = info.get("config").cloned().unwrap_or(Value::Null);
    let dataset = ["zfs.pool_name", "source"]
        .iter()
        .map(|key| text(&config, key))
        .find(|dataset| !dataset.is_empty());
    Ok(Pool {
        name: name.to_string(),
        driver: text(&info, "driver"),
        dataset,
    })
}

fn profile_instances(host: &dyn VolumeHost, profile: &str) -> Result<Vec<String>> {
    let info = host.incus_query(&format!("/1.0/profiles/{profile}"))?;
    let used = info.get("used_by").cloned().unwrap_or(Value::Null);
    Ok(strings(&used)
        .into_iter()
        .filter_map(instance_of)
        .map(str::to_string)
        .collect())
}

fn attached(
    host: &dyn VolumeHost,
    used_by: &Value,
    cache: &mut BTreeMap<String, Vec<String>>,
) -> Result<Vec<String>> {
    let mut found = BTreeSet::new();
    for url in strings(used_by) {
        if let Some(name) = instance_of(url) {
            found.insert(name.to_string());
        } else if let Some(profile) = profile_of(url) {
            if !cache.contains_key(profile) {
                let names = profile_instances(host, profile)?;
                cache.insert(profile.to_string(), names);
            }
            found.extend(cache.get(profile).cloned().unwrap_or_default());
        }
    }
    Ok(found.into_iter().collect())
}

/// Read every pool and every custom volume of it.
pub(super) fn read(host: &dyn VolumeHost) -> Result<Inventory> {
    let urls = host.incus_query("/1.0/storage-pools")?;
    let mut inventory = Inventory::default();
    let mut profiles = BTreeMap::new();
    for url in strings(&urls) {
        let Some(name) = url.rsplit('/').next().filter(|n| !n.is_empty()) else {
            return Err(Error::failed(format!("odd storage pool entry: {url}")));
        };
        inventory.pools.push(pool_of(host, name)?);
        let list = host.incus_query(&format!(
            "/1.0/storage-pools/{name}/volumes/custom?recursion=1"
        ))?;
        for volume in list.as_array().map(Vec::as_slice).unwrap_or_default() {
            let used_by = volume.get("used_by").cloned().unwrap_or(Value::Null);
            inventory.volumes.push(Volume {
                pool: name.to_string(),
                name: text(volume, "name"),
                content: Content::parse(&text(volume, "content_type")),
                instances: attached(host, &used_by, &mut profiles)?,
            });
        }
    }
    Ok(inventory)
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::Fake;
    use super::*;
    use serde_json::json;

    #[test]
    fn urls_of_instances_and_profiles() {
        assert_eq!(instance_of("/1.0/instances/ct1"), Some("ct1"));
        assert_eq!(
            instance_of("/1.0/instances/ct1?project=default"),
            Some("ct1")
        );
        assert_eq!(instance_of("/1.0/instances/ct1/snapshots/s0"), Some("ct1"));
        assert_eq!(instance_of("/1.0/instances/ct1?project=other"), None);
        assert_eq!(instance_of("/1.0/profiles/default"), None);
        assert_eq!(profile_of("/1.0/profiles/web"), Some("web"));
        assert_eq!(profile_of("/1.0/profiles/web?project=other"), None);
    }

    #[test]
    fn reads_pools_volumes_and_profiles() {
        let fake = Fake::default();
        fake.pool(
            "fast",
            "zfs",
            &[("zfs.pool_name", "fast/incus"), ("source", "/dev/x")],
            &[(
                "data",
                "filesystem",
                &[
                    "/1.0/instances/ct1?project=default",
                    "/1.0/instances/other?project=lab",
                    "/1.0/profiles/web",
                    "/1.0/instances/ct2/snapshots/s0",
                ],
            )],
        );
        fake.pool(
            "slow",
            "dir",
            &[("source", "/srv/slow")],
            &[("iso1", "iso", &[])],
        );
        fake.answers.borrow_mut().insert(
            "/1.0/profiles/web".into(),
            json!({"used_by": ["/1.0/instances/ct3", "/1.0/instances/ct4?project=lab"]}),
        );
        let inv = read(&fake).unwrap();
        assert_eq!(inv.pools.len(), 2);
        assert_eq!(
            inv.pools.first().unwrap().dataset.as_deref(),
            Some("fast/incus")
        );
        assert_eq!(
            inv.pools.get(1).unwrap().dataset.as_deref(),
            Some("/srv/slow")
        );
        let data = inv.volumes.first().unwrap();
        assert_eq!(data.id(), "fast/data");
        assert_eq!(data.instances, ["ct1", "ct2", "ct3"]);
        assert_eq!(inv.volumes.get(1).unwrap().content, Content::Iso);
    }

    #[test]
    fn an_incus_error_is_an_error() {
        let fake = Fake::default();
        assert!(read(&fake).is_err());
    }
}
