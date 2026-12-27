//! The reads of the notification channels (`hs sys notify ...`, scripts/notify-channel.sh). Nothing is sent and nothing is changed.

pub(crate) mod apply;
pub(crate) mod channel;
pub(crate) mod channels;
pub(crate) mod plan;
pub(crate) mod providers;
pub(crate) mod send;
pub(crate) mod start;

use std::collections::BTreeMap;

/// `read -r` with `IFS` a tab: tabs in front are dropped, a run of tabs is one separator, and the last name gets the rest of the line
/// without the tabs at its end. Fewer fields than names leave the rest empty.
pub(crate) fn tab_fields<const COUNT: usize>(line: &str) -> [&str; COUNT] {
    let mut fields = [""; COUNT];
    let mut rest = line.trim_start_matches('\t');
    for (index, slot) in fields.iter_mut().enumerate() {
        if index + 1 == COUNT {
            *slot = rest.trim_end_matches('\t');
            break;
        }
        let (field, after) = rest.split_once('\t').unwrap_or((rest, ""));
        *slot = field;
        rest = after.trim_start_matches('\t');
    }
    fields
}

/// `dash` of the script: `-` for an empty text.
pub(crate) fn dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

/// What a provider that has no `caps` carries.
const DEFAULT_CAPS: &str = "alarm status digest";

/// `caps_of` of the script, with the spaces made commas: the message classes a provider carries; the standard ones when it says none.
pub(crate) fn carried_classes(caps: Option<&str>) -> String {
    match caps {
        Some(text) if !text.is_empty() => text,
        _ => DEFAULT_CAPS,
    }
    .replace(' ', ",")
}

/// One setting of a provider, a line of its `fields`.
pub(crate) struct Setting<'a> {
    pub(crate) label: &'a str,
    pub(crate) kind: &'a str,
    pub(crate) needed: &'a str,
    pub(crate) pattern: &'a str,
}

/// `load_fields`: the settings by key. A key that comes twice keeps its last line, a last line without a newline is not read.
pub(crate) fn settings_of(fields: &str) -> BTreeMap<&str, Setting<'_>> {
    let mut settings = BTreeMap::new();
    let mut rows: Vec<&str> = fields.split('\n').collect();
    rows.pop();
    for row in rows {
        let [key, label, kind, needed, pattern] = tab_fields::<5>(row);
        if !key.is_empty() {
            settings.insert(
                key,
                Setting {
                    label,
                    kind,
                    needed,
                    pattern,
                },
            );
        }
    }
    settings
}
