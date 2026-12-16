//! When a change takes effect (ADR 0002 rule 4): the two sentences of scripts/lib/effect.sh that every plan of a change of the configuration says
//! before the Apply button.

/// `effect_now`.
pub(crate) const NOW: &str = "This takes effect at once; no rebuild is needed.";

/// `effect_rebuild`: the sentence and how long the last rebuild took, as `rebuild_took` says it. `seconds` is the text of
/// `last-rebuild-seconds`; anything but digits is no time.
pub(crate) fn rebuild_sentence(seconds: Option<&str>) -> String {
    let took = seconds
        .map(|text| text.trim_end_matches('\n'))
        .filter(|text| !text.is_empty() && text.chars().all(|digit| digit.is_ascii_digit()))
        .and_then(|text| text.parse::<u64>().ok())
        .map_or_else(
            || {
                " A rebuild takes several minutes; none has been timed on this server yet."
                    .to_string()
            },
            |seconds| {
                format!(
                    " The last rebuild took about {} min.",
                    seconds.saturating_add(59) / 60
                )
            },
        );
    format!("This takes effect with hs rebuild.{took}")
}
