//! `validate_change` and `share_name_refusal` of scripts/web-serve.py: whether the fields of a plan or start are a change of the
//! allowlist, and what goes to the input of the script.

use hobnix_core::Secret;
use hobnix_core::api::allow::Changes;
use hobnix_core::api::socket::PlanRequest;
use serde_json::{Map, Value};

const CONFIRM_MAX: usize = 97;
const STDIN_MAX: usize = 256;
const SELECTION_MAX: usize = 20_000;
const SELECTION_BYTES: usize = 4 * 1024 * 1024;
const NAME_MAX: usize = 255;
const DRAFT_MAX: usize = 65_536;
const SECRET_MAX: usize = 65_536;
const COMPOSE_MAX: usize = 262_144;
const ENV_MAX: usize = 65_536;
const VALUE_MAX: usize = 4096;
const NAMES_MAX: usize = 200;

/// An allowed change.
pub(super) struct Accepted {
    /// The input of the script, when the change has one.
    pub(super) input: Option<Secret>,
}

/// None for a change that is refused.
pub(super) fn validate(changes: &Changes, request: &PlanRequest) -> Option<Accepted> {
    let args: Vec<&str> = request.args.iter().map(String::as_str).collect();
    let hit = changes.check(&request.area, &args)?;
    if let Some(confirm) = &request.confirm {
        let allowed =
            |character: char| character.is_ascii_alphanumeric() || "._: -".contains(character);
        if confirm.is_empty() || confirm.len() > CONFIRM_MAX || !confirm.chars().all(allowed) {
            return None;
        }
    }
    let line = match &request.stdin {
        None => None,
        Some(stdin) => {
            let text = stdin.expose();
            let length = text.chars().count();
            if !hit.stdin || length == 0 || length > STDIN_MAX || text.contains(['\r', '\n', '\0'])
            {
                return None;
            }
            Some(Secret::new(format!("{text}\n")))
        }
    };
    if let Some(document) = &request.document {
        if line.is_some() || request.selection.is_some() || !hit.document {
            return None;
        }
        // the value of a package's secret goes to that change only, and that change takes nothing else
        let is_value = document
            .as_object()
            .is_some_and(|object| only(object, &["secret"]));
        let sets_secret = request.area == "pkg" && args.first() == Some(&"secret-set");
        if is_value != sets_secret {
            return None;
        }
        return document_text(document).map(accepted);
    }
    if let Some(selection) = &request.selection {
        if line.is_some() || !hit.selection {
            return None;
        }
        return selection_text(selection).map(accepted);
    }
    Some(Accepted { input: line })
}

fn accepted(text: String) -> Accepted {
    Accepted {
        input: Some(Secret::new(text)),
    }
}

/// The names of a file manager selection, each ended by a NUL.
fn selection_text(names: &[String]) -> Option<String> {
    if names.len() > SELECTION_MAX {
        return None;
    }
    let mut text = String::new();
    for name in names {
        let length = name.chars().count();
        if length == 0 || length > NAME_MAX || name.contains(['\0', '/']) {
            return None;
        }
        text.push_str(name);
        text.push('\0');
    }
    (text.len() <= SELECTION_BYTES).then_some(text)
}

/// A string without NUL of at most `max` bytes.
fn bounded(value: Option<&Value>, max: usize) -> Option<&str> {
    value?
        .as_str()
        .filter(|text| !text.contains('\0') && text.len() <= max)
}

/// Whether the object has exactly these keys.
fn only(object: &Map<String, Value>, keys: &[&str]) -> bool {
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

fn variable_name(name: &str) -> bool {
    let first = name
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic() || character == '_');
    first
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// `_document_bytes`: the value of a package's secret, a package draft, a compose file with its `.env`, or a compose file with variables to set and remove.
fn document_text(document: &Value) -> Option<String> {
    let object = document.as_object()?;
    if only(object, &["secret"]) {
        return bounded(object.get("secret"), SECRET_MAX)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
    }
    if only(object, &["manifest"]) {
        return bounded(object.get("manifest"), DRAFT_MAX).map(str::to_owned);
    }
    let compose = bounded(object.get("compose"), COMPOSE_MAX)?;
    if only(object, &["compose", "env"]) {
        let env = bounded(object.get("env"), ENV_MAX).filter(|env| !env.contains('\r'))?;
        return Some(format!("{compose}\0*{env}\0"));
    }
    if !only(object, &["compose", "set", "remove"]) {
        return None;
    }
    let set = object.get("set")?.as_object()?;
    let mut remove = object
        .get("remove")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    let mut names: Vec<&str> = set.keys().map(String::as_str).collect();
    names.sort_unstable();
    remove.sort_unstable();
    let mut text = format!("{compose}\0");
    for name in &names {
        let value = set.get(*name)?.as_str()?;
        if !variable_name(name)
            || value.contains(['\0', '\r', '\n'])
            || value.chars().count() > VALUE_MAX
        {
            return None;
        }
        for part in ["+", name, "=", value, "\0"] {
            text.push_str(part);
        }
    }
    for name in remove {
        if !variable_name(name) || names.contains(&name) {
            return None;
        }
        names.push(name);
        for part in ["-", name, "\0"] {
            text.push_str(part);
        }
    }
    (names.len() <= NAMES_MAX).then_some(text)
}

/// Why a refused change was refused when a share name is too long (code `share.name-too-long`). It only words the answer.
pub(super) fn share_name_refusal(area: &str, args: &[String]) -> Option<&'static str> {
    if !matches!(area, "shares" | "users") {
        return None;
    }
    let first = args.first()?;
    let action = args.get(1)?.as_str();
    // (the name, whether it would be a new share)
    let mut names: Vec<(&str, bool)> = Vec::new();
    if area == "shares" {
        let name = if matches!(action, "purge" | "undelete") {
            kept_name(first).unwrap_or("")
        } else {
            first
        };
        names.push((name, action == "add"));
        if action == "rename"
            && args.get(2).is_some_and(|flag| flag == "--to")
            && let Some(to) = args.get(3)
        {
            names.push((to, true));
        }
    } else if action == "group-add" {
        for pair in args.get(2..)?.windows(2) {
            if let [flag, value] = pair
                && flag == "--access"
            {
                let name = value
                    .split_once('=')
                    .map_or(value.as_str(), |(name, _)| name);
                names.push((name, false));
            }
        }
    }
    let plain = |name: &str| {
        !name.starts_with('-')
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    let (_, new) = names
        .into_iter()
        .find(|(name, new)| name.len() > if *new { 41 } else { 80 } && plain(name))?;
    Some(if new {
        "The share name is too long: a new share name has at most 41 characters."
    } else {
        "The share name is longer than 80 characters, the most Samba takes. Give the share a shorter name on the server: \
         hs share <share> rename <new>"
    })
}

/// The share of a kept folder `<name>.deleted-YYYYMMDD`.
fn kept_name(folder: &str) -> Option<&str> {
    let (name, date) = folder.rsplit_once(".deleted-")?;
    (date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit())).then_some(name)
}
