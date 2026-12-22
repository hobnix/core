//! The text of a push message as `scripts/lib/ntfy.sh` makes it: the category with its icon and priority, and the markdown body with its footer.

use crate::Result;
use crate::system::Host;
use regex::Regex;

/// `ntfy_category`: the icon and the priority of a category; the ones of `info` for any other name.
pub(super) fn category_facts(name: &str) -> (&'static str, &'static str) {
    match name {
        "alarm" => ("rotating_light", "urgent"),
        "lock" => ("closed_lock_with_key", "urgent"),
        "problem" => ("warning", "high"),
        "ok" => ("white_check_mark", "default"),
        "start" => ("arrow_up", "low"),
        "stop" => ("arrow_down", "low"),
        "heartbeat" => ("heartbeat", "min"),
        _ => ("information_source", "default"),
    }
}

/// `ntfy_category_for`: the category of a caller that names only a priority.
pub(super) fn category_for(priority: &str) -> &'static str {
    match priority {
        "urgent" => "alarm",
        "high" => "problem",
        "low" => "start",
        _ => "info",
    }
}

/// Whether the line already is markdown and stays as it is.
fn is_markdown(line: &str) -> bool {
    line.is_empty()
        || ["**", "- ", "#", ">", "* ", "1. "]
            .iter()
            .any(|lead| line.starts_with(lead))
}

/// `Details: <command>` style endings set in code, and a full stop that ended up inside the code moved out.
fn code_endings(line: &str) -> String {
    let ending = Regex::new(
        "(Details|Run|Try|Start one|Replace it with|Set who may use it|Done with it\\?|Look at): (.+)$",
    );
    let set = ending.map_or_else(
        |_| line.to_string(),
        |pattern| pattern.replace(line, "${1}: `${2}`").into_owned(),
    );
    match set.strip_suffix(".`") {
        Some(front) => format!("{front}`."),
        None => set,
    }
}

/// `ntfy_md`: plain lines to markdown (see the script for the rules).
pub(super) fn markdown(message: &str) -> String {
    let lines: Vec<&str> = message.split('\n').collect();
    let filled = lines.iter().filter(|line| !line.is_empty()).count();
    let paragraphs = lines.iter().any(|line| line.is_empty());
    let count = if paragraphs { 1 } else { filled };
    let out: Vec<String> = lines
        .iter()
        .map(|line| {
            if is_markdown(line) {
                (*line).to_string()
            } else if line.contains('`') {
                if count > 1 {
                    format!("- {line}")
                } else {
                    (*line).to_string()
                }
            } else {
                let escaped = line.replace('<', "\\<").replace('>', "\\>");
                let coded = code_endings(&escaped);
                if count > 1 {
                    format!("- {coded}")
                } else {
                    coded
                }
            }
        })
        .collect();
    out.join("\n")
}

/// `ntfy_body`: the markdown body as it is sent, with an italic footer of host and time unless it is the heartbeat.
pub(super) fn body(host: &Host, message: &str, category: &str) -> Result<String> {
    let mut text = markdown(message).trim_end_matches('\n').to_string();
    if category != "heartbeat" {
        let route = host.notify_route();
        text.push_str(
            &[
                "\n\n_",
                &route.host_name()?,
                " · ",
                &route.footer_time()?,
                "_",
            ]
            .concat(),
        );
    }
    Ok(text)
}
