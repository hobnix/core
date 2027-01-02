//! One service description as scripts/services.py reads it: the values are taken as Python prints them, without judging them.

use crate::system::Host;
use toml::{Table, Value};

/// The containers and ports whose web page is an admin interface (`ADMIN_TARGETS` of scripts/services.py; tests/services-rust.sh holds
/// the two together).
const ADMIN_TARGETS: [(&str, i64); 9] = [
    ("docker", 80),
    ("docker", 9000),
    ("docker", 3552),
    ("zoraxy", 8000),
    ("monitoring", 3000),
    ("monitoring", 80),
    ("uptime-kuma", 3001),
    ("paperclip", 3100),
    ("stalwart", 8080),
];

/// A description that could be read.
pub(crate) struct Descriptor(Table);

/// Every service by the name of its file; None for a file that cannot be read.
pub(crate) fn all(host: &Host) -> Vec<(String, Option<Descriptor>)> {
    host.service_files()
        .all()
        .into_iter()
        .map(|file| {
            let table = file.text.and_then(|text| text.parse::<Table>().ok());
            (file.name, table.map(Descriptor))
        })
        .collect()
}

/// `str(value)` of Python for what a description holds.
fn printed(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Boolean(true) => "True".to_string(),
        Value::Boolean(false) => "False".to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => format!("{number:?}"),
        Value::Datetime(when) => when.to_string(),
        // Python would print its own notation; a description has no list or table where a text is read
        Value::Array(_) | Value::Table(_) => String::new(),
    }
}

/// Whether Python takes the value for true.
fn is_true(value: &Value) -> bool {
    match value {
        Value::String(text) => !text.is_empty(),
        Value::Boolean(is) => *is,
        Value::Integer(number) => *number != 0,
        Value::Float(number) => *number != 0.0,
        Value::Array(list) => !list.is_empty(),
        Value::Table(table) => !table.is_empty(),
        Value::Datetime(_) => true,
    }
}

impl Descriptor {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value as text, when the key is there.
    pub(crate) fn text(&self, key: &str) -> Option<String> {
        self.0.get(key).map(printed)
    }

    /// The value as text, when Python takes it for true.
    pub(crate) fn filled(&self, key: &str) -> Option<String> {
        self.0.get(key).filter(|value| is_true(value)).map(printed)
    }

    pub(crate) fn list(&self, key: &str) -> Vec<String> {
        let list = self.0.get(key).and_then(Value::as_array);
        list.into_iter().flatten().map(printed).collect()
    }

    /// `names`, else the name of the service.
    pub(crate) fn names(&self, name: &str) -> Vec<String> {
        if self.0.contains_key("names") {
            self.list("names")
        } else {
            vec![name.to_string()]
        }
    }

    pub(crate) fn exposure(&self) -> String {
        self.text("exposure")
            .unwrap_or_else(|| "private-ok".to_string())
    }

    /// The wants that are on, in the order of the file.
    pub(crate) fn wants(&self) -> Vec<String> {
        let wants = self.0.get("want").and_then(Value::as_table);
        wants
            .into_iter()
            .flatten()
            .filter(|(_, value)| is_true(value))
            .map(|(want, _)| want.clone())
            .collect()
    }

    /// `container` or `host`, as `target_of` prints them.
    pub(crate) fn machine_or_none(&self) -> String {
        self.filled("container")
            .or_else(|| self.text("host"))
            .unwrap_or_else(|| "None".to_string())
    }

    pub(crate) fn port_or_none(&self) -> String {
        self.text("port").unwrap_or_else(|| "None".to_string())
    }

    pub(crate) fn is_admin(&self) -> bool {
        self.exposure() == "never-public" || self.is_admin_page()
    }

    /// An admin page by its own flag or by its container and port: never public as a whole.
    pub(crate) fn is_admin_page(&self) -> bool {
        let container = self.0.get("container").and_then(Value::as_str);
        let port = self.0.get("port").and_then(Value::as_integer);
        self.0.get("admin") == Some(&Value::Boolean(true))
            || ADMIN_TARGETS
                .iter()
                .any(|(name, number)| container == Some(*name) && port == Some(*number))
    }

    /// The value of a key as it is in the file.
    pub(crate) fn value(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }
}
