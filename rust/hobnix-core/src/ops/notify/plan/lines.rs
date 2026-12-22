//! The lines of a plan that is allowed, as the `case "$action"` of scripts/notify-change.sh prints them.

use super::{NotifyAction, NotifyPlan, NotifyRequest};

fn add(request: &NotifyRequest, provider: &str, plan: &mut NotifyPlan) {
    let name = &request.name;
    plan.heading = format!("add the channel {name} ({provider})");
    plan.steps.push(format!(
        "save the settings of {name} (the secret stays on the server and is never shown again)"
    ));
    let carries = if request.categories.is_empty() {
        "alarm, status, digest (the default)"
    } else {
        &request.categories
    };
    plan.steps.push(format!("it carries: {carries}"));
    plan.notes
        .push("Try it afterwards with the Test button.".to_string());
}

fn set(request: &NotifyRequest, plan: &mut NotifyPlan) {
    plan.heading = format!("change the channel {}", request.name);
    if !request.enabled.is_empty() {
        let word = if request.enabled == "yes" {
            "on"
        } else {
            "off"
        };
        plan.steps.push(format!("switch it {word}"));
    }
    if !request.min_priority.is_empty() {
        plan.steps.push(format!(
            "the lowest priority it gets: {}",
            request.min_priority
        ));
    }
    if !request.quiet.is_empty() {
        plan.steps.push(format!("quiet hours: {}", request.quiet));
    }
    if !request.categories.is_empty() {
        plan.steps
            .push(format!("it carries: {}", request.categories));
    }
    if !request.sets.is_empty() || !request.secrets.is_empty() {
        // each word ends with a blank, also the last, as the script writes it
        let mut words: Vec<String> = request
            .sets
            .iter()
            .map(|pair| format!("{} ", pair.split('=').next().unwrap_or_default()))
            .collect();
        words.extend(request.secrets.iter().map(|key| format!("{key} (secret) ")));
        plan.steps.push(format!("new settings: {}", words.concat()));
    }
}

fn remove(request: &NotifyRequest, plan: &mut NotifyPlan) {
    let name = &request.name;
    plan.heading = format!("remove the channel {name}");
    plan.steps
        .push("delete its settings, the secret with them".to_string());
    plan.danger = Some(format!(
        "You stop hearing from this server through {name}. Adding it again needs the secret again."
    ));
    plan.confirm_name = Some(name.clone());
}

/// `hs notify channel <action> [<name>] ...` as the plan shows it: never the secret.
fn command(request: &NotifyRequest, provider: &str) -> String {
    let mut words: Vec<String> = ["hs", "notify", "channel", request.action.word()]
        .map(String::from)
        .into();
    if request.action != NotifyAction::Migrate {
        words.push(request.name.clone());
    }
    let options = [
        (
            "--provider",
            if request.action == NotifyAction::Add {
                provider
            } else {
                ""
            },
        ),
        ("--min-priority", request.min_priority.as_str()),
        ("--quiet", request.quiet.as_str()),
        ("--enabled", request.enabled.as_str()),
        ("--categories", request.categories.as_str()),
    ];
    for (flag, value) in options {
        if !value.is_empty() {
            words.extend([flag.to_string(), value.to_string()]);
        }
    }
    for pair in &request.sets {
        words.extend(["--set".to_string(), pair.clone()]);
    }
    for key in &request.secrets {
        words.extend(["--secret".to_string(), key.clone()]);
    }
    if request.action == NotifyAction::Remove {
        words.push("--yes".to_string());
    }
    words.join(" ")
}

/// The plan of an allowed change.
pub(super) fn of(request: &NotifyRequest, provider: &str) -> NotifyPlan {
    let mut plan = NotifyPlan {
        heading: String::new(),
        steps: Vec::new(),
        notes: Vec::new(),
        danger: None,
        confirm_name: None,
        command: command(request, provider),
    };
    match request.action {
        NotifyAction::Add => add(request, provider, &mut plan),
        NotifyAction::Set => set(request, &mut plan),
        NotifyAction::Remove => remove(request, &mut plan),
        NotifyAction::Test => {
            plan.heading = format!("send a test message to {}", request.name);
            plan.steps.push(
                "hand one message to the channel, whatever its minimum priority, classes and the quiet hours"
                    .to_string(),
            );
        }
        NotifyAction::Migrate => {
            plan.heading = "write the channels as files".to_string();
            plan.steps.push(
                "turn the channels derived from the old settings into files (nothing is lost)"
                    .to_string(),
            );
        }
    }
    plan
}
