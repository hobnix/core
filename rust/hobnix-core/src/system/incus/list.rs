//! Reads the answer of `incus list -f json`. Which value comes from where, and what counts as absent, is that of the `jq` filter of
//! `list()` in scripts/manage-ct.sh: `null`, `false` and a missing key take the default, an empty text does not. Where the filter
//! would print or fail on a value that Incus does not produce, the whole answer is refused here.
//!
//! An error names the instance and the place in the answer, never a value: the configuration of an instance can hold secrets.

use super::{Instance, InstanceType};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use serde_json::{Map, Value};

/// A value that is not of the JSON type that Incus documents.
#[derive(Debug)]
struct WrongType {
    /// The object the value is in, such as `state.memory`.
    path: &'static str,
    key: String,
    expected: &'static str,
}

/// An object of the answer, or the lack of one: every value of an object that is not there is absent.
#[derive(Debug, Clone, Copy)]
struct Fields<'a> {
    path: &'static str,
    map: Option<&'a Map<String, Value>>,
}

impl<'a> Fields<'a> {
    fn of(path: &'static str, value: &'a Value) -> Result<Fields<'a>, WrongType> {
        let map = value.as_object().ok_or_else(|| WrongType {
            path,
            key: String::new(),
            expected: "an object",
        })?;
        Ok(Fields {
            path,
            map: Some(map),
        })
    }

    fn raw(self, key: &str) -> Option<&'a Value> {
        self.map.and_then(|map| map.get(key))
    }

    /// The value as `//` of jq sees it: None for a missing key, `null` and `false`.
    fn present(self, key: &str) -> Option<&'a Value> {
        self.raw(key)
            .filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
    }

    fn wrong(self, key: &str, expected: &'static str) -> WrongType {
        WrongType {
            path: self.path,
            key: key.to_string(),
            expected,
        }
    }

    /// The object under `key`; `path` is what its values are named after.
    fn object(self, key: &str, path: &'static str) -> Result<Option<Fields<'a>>, WrongType> {
        let Some(value) = self.present(key) else {
            return Ok(None);
        };
        let map = value
            .as_object()
            .ok_or_else(|| self.wrong(key, "an object"))?;
        Ok(Some(Fields {
            path,
            map: Some(map),
        }))
    }

    fn object_or_empty(self, key: &str, path: &'static str) -> Result<Fields<'a>, WrongType> {
        let empty = Fields { path, map: None };
        Ok(self.object(key, path)?.unwrap_or(empty))
    }

    fn list(self, key: &str) -> Result<&'a [Value], WrongType> {
        match self.present(key) {
            None => Ok(&[]),
            Some(Value::Array(entries)) => Ok(entries),
            Some(_) => Err(self.wrong(key, "a list")),
        }
    }

    fn text(self, key: &str) -> Result<Option<&'a str>, WrongType> {
        self.present(key)
            .map(|value| value.as_str().ok_or_else(|| self.wrong(key, "a text")))
            .transpose()
    }

    fn owned_text(self, key: &str) -> Result<Option<String>, WrongType> {
        Ok(self.text(key)?.map(str::to_string))
    }

    /// 0 when absent.
    fn integer(self, key: &str) -> Result<i64, WrongType> {
        self.present(key).map_or(Ok(0), |value| {
            value
                .as_i64()
                .ok_or_else(|| self.wrong(key, "an integer within range"))
        })
    }
}

fn unreadable(action: &'static str, object: &str) -> SystemError {
    SystemError::new(
        SystemName::Incus,
        action,
        object,
        SystemErrorKind::Unparsable,
    )
}

/// The same answer as records, for a reader of what [`Instance`] does not keep.
pub(super) fn records(answer: &[u8]) -> Result<Vec<Value>, SystemError> {
    serde_json::from_slice(answer).map_err(|_not_a_list| {
        SystemError::new(
            SystemName::Incus,
            "list",
            "instances",
            SystemErrorKind::Unparsable,
        )
    })
}

/// Every instance of the answer, in its order.
pub(super) fn parse(answer: &[u8]) -> Result<Vec<Instance>, SystemError> {
    let value: Value = serde_json::from_slice(answer)
        .map_err(|error| unreadable("list", "instances").because(error))?;
    let Value::Array(entries) = value else {
        return Err(unreadable("list", "instances").with_detail("the answer is not a list"));
    };
    entries
        .iter()
        .enumerate()
        .map(|(position, entry)| read_instance(position, entry))
        .collect()
}

/// `position` names the entry in an error when it has no name.
fn read_instance(position: usize, entry: &Value) -> Result<Instance, SystemError> {
    let name = entry.get("name").and_then(Value::as_str);
    let refused = |what: String| {
        let object = name.map_or_else(|| format!("#{position}"), str::to_string);
        unreadable("read the instance", &object).with_detail(&what)
    };
    let Some(name) = name else {
        return Err(refused("it has no name".to_string()));
    };
    Fields::of("the entry", entry)
        .and_then(|record| instance(name, record))
        .map_err(|wrong| {
            let separator = if wrong.key.is_empty() { "" } else { "." };
            refused(format!(
                "{}{separator}{} is not {}",
                wrong.path, wrong.key, wrong.expected
            ))
        })
}

fn instance(name: &str, record: Fields<'_>) -> Result<Instance, WrongType> {
    let state = record.object_or_empty("state", "state")?;
    let config = record.object_or_empty("config", "config")?;
    // Incus always gives the devices, and the jq filter fails without them
    let devices = Fields::of(
        "expanded_devices",
        record.raw("expanded_devices").unwrap_or(&Value::Null),
    )?;
    let status = match record.raw("status") {
        None | Some(Value::Null) => None,
        Some(Value::String(status)) => Some(status.clone()),
        Some(_) => return Err(record.wrong("status", "a text")),
    };
    let is_virtual_machine = record.raw("type").and_then(Value::as_str) == Some("virtual-machine");
    let (snapshot_count, last_snapshot_created_at) = snapshots(record)?;
    let eth0 = devices.object_or_empty("eth0", "expanded_devices.eth0")?;
    let root = devices.object_or_empty("root", "expanded_devices.root")?;
    let memory = state.object_or_empty("memory", "state.memory")?;
    let cpu = state.object_or_empty("cpu", "state.cpu")?;
    Ok(Instance {
        name: name.to_string(),
        instance_type: if is_virtual_machine {
            InstanceType::VirtualMachine
        } else {
            InstanceType::Container
        },
        status,
        ipv4: ipv4(state)?,
        memory_limit: config.owned_text("limits.memory")?,
        cpu_limit: config.owned_text("limits.cpu")?,
        is_autostart: config.text("boot.autostart")? == Some("true"),
        has_pinned_mac: eth0.text("hwaddr")?.is_some_and(|mac| !mac.is_empty()),
        nesting: config.owned_text("security.nesting")?,
        root_size: root.owned_text("size")?,
        snapshot_count,
        last_snapshot_created_at,
        memory_usage: memory.integer("usage")?,
        cpu_usage: cpu.integer("usage")?,
        bindings: bindings(devices)?,
        last_used_at: record.owned_text("last_used_at")?,
        managed_by: config.owned_text("user.hs.managed_by")?,
    })
}

/// The first IPv4 address of `eth0`; of `enp5s0`, the name inside a virtual machine, only when there is no `eth0`.
fn ipv4(state: Fields<'_>) -> Result<Option<String>, WrongType> {
    let network = state.object_or_empty("network", "state.network")?;
    let interface = match network.object("eth0", "state.network.eth0")? {
        Some(interface) => Some(interface),
        None => network.object("enp5s0", "state.network.enp5s0")?,
    };
    let Some(interface) = interface else {
        return Ok(None);
    };
    for entry in interface.list("addresses")? {
        let address = Fields::of("an entry of addresses", entry)?;
        if address.text("family")? == Some("inet") {
            return address.owned_text("address");
        }
    }
    Ok(None)
}

/// How many snapshots there are, and when the last one of the list was made.
fn snapshots(record: Fields<'_>) -> Result<(usize, Option<String>), WrongType> {
    let snapshots = record.list("snapshots")?;
    let created_at = match snapshots.last() {
        Some(last) => Fields::of("the last snapshot", last)?.owned_text("created_at")?,
        None => None,
    };
    Ok((snapshots.len(), created_at))
}

/// The disk devices other than the one mounted at `/`; a disk without a path counts, a device that is `null` does not.
fn bindings(devices: Fields<'_>) -> Result<usize, WrongType> {
    let mut count = 0;
    let values = devices.map.into_iter().flat_map(Map::values);
    for value in values.filter(|value| !value.is_null()) {
        let device = Fields::of("a device of expanded_devices", value)?;
        if device.text("type")? == Some("disk") && device.text("path")? != Some("/") {
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests;
