//! The checks of the settings of a channel against the fields of its provider, and for `add` the provider's own `check`.

use super::{NotifyAction, NotifyRequest, PlanStop, refuse};
use crate::Secret;
use crate::ops::notify::{carried_classes, settings_of};
use crate::system::Host;
use regex::Regex;
use std::collections::BTreeMap;

/// The fields of a provider, by key.
type Fields<'a> = BTreeMap<&'a str, crate::ops::notify::Setting<'a>>;

/// The text settings of the request, each key once, the last value counting.
fn texts(
    request: &NotifyRequest,
    fields: &Fields<'_>,
    provider: &str,
) -> Result<Vec<(String, String)>, PlanStop> {
    let mut found: Vec<(String, String)> = Vec::new();
    for pair in &request.sets {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if fields.get(key).map(|field| field.kind) != Some("text") {
            return Err(refuse(
                "notify.setting-unknown",
                format!(
                    "{provider} has no text setting called {key} (a secret goes in with --secret)."
                ),
            ));
        }
        if value.contains(['\n', '\t']) {
            return Err(refuse(
                "notify.value-multiline",
                format!("the value of {key} is one line without a tab"),
            ));
        }
        found.retain(|(known, _)| known != key);
        found.push((key.to_string(), value.to_string()));
    }
    Ok(found)
}

/// The secret setting of the request with the secret that came on the input.
fn secrets(
    request: &NotifyRequest,
    fields: &Fields<'_>,
    provider: &str,
) -> Result<Vec<(String, Secret)>, PlanStop> {
    let mut found = Vec::new();
    for key in &request.secrets {
        let Some(field) = fields
            .get(key.as_str())
            .filter(|field| field.kind == "secret")
        else {
            return Err(refuse(
                "notify.secret-unknown",
                format!("{key} is not a secret setting of {provider}."),
            ));
        };
        match request
            .secret
            .as_ref()
            .filter(|secret| !secret.expose().is_empty())
        {
            Some(secret) => found.push((key.clone(), Secret::new(secret.expose()))),
            None => return Err(PlanStop::Needs(field.label.to_string())),
        }
    }
    Ok(found)
}

/// Every value that is not empty has the shape its field asks for (`[[ value =~ pattern ]]`).
fn patterns(
    fields: &Fields<'_>,
    texts: &[(String, String)],
    secrets: &[(String, Secret)],
) -> Result<(), PlanStop> {
    let all = texts
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .chain(
            secrets
                .iter()
                .map(|(key, value)| (key.as_str(), value.expose())),
        );
    for (key, value) in all {
        let pattern = fields.get(key).map_or("-", |field| field.pattern);
        let pattern = if pattern.is_empty() { "-" } else { pattern };
        let fits = pattern == "-"
            || value.is_empty()
            || Regex::new(pattern).is_ok_and(|expression| expression.is_match(value));
        if !fits {
            let label = fields.get(key).map_or(key, |field| field.label);
            return Err(refuse(
                "notify.value-invalid",
                format!("the value of {label} does not look right"),
            ));
        }
    }
    Ok(())
}

/// The message classes the provider can carry.
fn classes(request: &NotifyRequest, provider: &str, carried: &str) -> Result<(), PlanStop> {
    for class in request
        .categories
        .split(',')
        .filter(|class| !class.is_empty())
    {
        if !carried.split(',').any(|known| known == class) {
            return Err(refuse(
                "notify.class-unsupported",
                format!(
                    "{provider} cannot carry {class} (it can carry: {}).",
                    carried.replace(',', ", ")
                ),
            ));
        }
    }
    Ok(())
}

/// A new channel has every required setting, and the provider says its settings are usable.
fn complete(
    host: &Host,
    provider: &str,
    fields: &Fields<'_>,
    texts: &[(String, String)],
    secrets: &[(String, Secret)],
) -> Result<(), PlanStop> {
    let is_given = |key: &str| {
        texts
            .iter()
            .any(|(known, value)| known == key && !value.is_empty())
            || secrets
                .iter()
                .any(|(known, value)| known == key && !value.expose().is_empty())
    };
    for (key, field) in fields {
        if field.needed == "required" && !is_given(key) {
            return Err(PlanStop::Needs(field.label.to_string()));
        }
    }
    let checked = host
        .notify_channels()
        .check_settings(provider, texts, secrets)
        .ok()
        .flatten();
    match checked.filter(|check| !check.is_good) {
        None => Ok(()),
        // no message is kept while a secret is among the settings
        Some(check) if check.said.is_empty() => Err(refuse(
            "notify.settings-unusable",
            "The settings are not usable.",
        )),
        Some(check) => Err(refuse("notify.settings-unusable", check.said)),
    }
}

/// All the checks of the settings of an `add` or a `set`.
pub(super) fn check(host: &Host, request: &NotifyRequest, provider: &str) -> Result<(), PlanStop> {
    let not_found = || {
        refuse(
            "notify.provider-unknown",
            format!("There is no provider called {provider}."),
        )
    };
    let info = host
        .notify_providers()
        .describe(provider)
        .ok()
        .flatten()
        .ok_or_else(not_found)?;
    let fields = settings_of(&info.fields);
    // a provider without a single field is no provider to the script (its rows say nothing)
    if fields.is_empty() {
        return Err(not_found());
    }
    let given_texts = texts(request, &fields, provider)?;
    let given_secrets = secrets(request, &fields, provider)?;
    patterns(&fields, &given_texts, &given_secrets)?;
    classes(request, provider, &carried_classes(info.caps.as_deref()))?;
    if request.action == NotifyAction::Add {
        complete(host, provider, &fields, &given_texts, &given_secrets)?;
    }
    Ok(())
}
