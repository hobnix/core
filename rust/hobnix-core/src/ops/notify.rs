//! The reads of the notification channels (`hs sys notify ...`, scripts/notify-channel.sh). Nothing is sent and nothing is changed.

pub(crate) mod providers;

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
