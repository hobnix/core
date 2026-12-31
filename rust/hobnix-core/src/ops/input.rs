//! What goes into an operation: the description of its input fields (ADR 0036 OP4) and what it reads or changes (OP5).

use crate::locks::{ConfigFile, InstanceName};
use serde::de::{self, Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};
use std::fmt;

/// The kind of value a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Text.
    Text,
    /// A whole number.
    Integer,
    /// Yes or no.
    Boolean,
    /// A list of texts.
    TextList,
}

/// One field of an input, as a front end needs it. The names are those the input type reads and writes.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    /// The name of the field in the input.
    pub name: &'static str,
    /// The kind of value it takes.
    pub kind: FieldKind,
    /// One English line about it.
    pub help: &'static str,
    /// Whether a call without it is refused.
    pub is_required: bool,
    /// Whether the command line takes it by its place, without its name.
    pub is_positional: bool,
}

/// The input of an operation that takes none: reads `{}` and `null`, refuses any key, and is written as `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoInput;

impl Serialize for NoInput {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_map(Some(0))?.end()
    }
}

impl<'de> Deserialize<'de> for NoInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<NoInput, D::Error> {
        deserializer.deserialize_any(NoInputVisitor)
    }
}

struct NoInputVisitor;

impl<'de> Visitor<'de> for NoInputVisitor {
    type Value = NoInput;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an empty object or null")
    }

    fn visit_unit<E: de::Error>(self) -> Result<NoInput, E> {
        Ok(NoInput)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<NoInput, A::Error> {
        match map.next_key::<String>()? {
            Some(key) => Err(de::Error::unknown_field(&key, &[])),
            None => Ok(NoInput),
        }
    }
}

/// What an operation does with a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// It only looks.
    Reads,
    /// It changes it.
    Changes,
}

/// Something on the machine that operations read or change, written `<kind>:<name>` (OP5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resource {
    /// All instances, containers and virtual machines: `instance:*`. No instance can be called `*`.
    Instances,
    /// One instance: `instance:<name>`.
    Instance(InstanceName),
    /// One file of settings: `config:machine.toml`.
    Config(ConfigFile),
    /// The installed packages: `packages`.
    Packages,
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Resource::Instances => f.write_str("instance:*"),
            Resource::Instance(name) => write!(f, "instance:{name}"),
            Resource::Config(file) => write!(f, "config:{}", file.name()),
            Resource::Packages => f.write_str("packages"),
        }
    }
}

/// One resource an operation touches with a given input, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What is touched.
    pub resource: Resource,
    /// Whether it is only read or also changed.
    pub access: Access,
}
