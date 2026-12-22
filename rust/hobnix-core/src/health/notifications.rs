//! The check of the notification channels (scripts/health-check.sh): while the storage is locked every service on this server is down, so one
//! enabled channel outside it must carry the alarms.

use super::Problem;
use crate::Result;
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The capability that switches the check on.
const CAPABILITY: &str = "notifications";

/// `chan_has_outside_alarm`: an enabled channel that carries `alarm` and whose provider says `outside`. As in the script the exit code of the
/// provider does not count, and a provider that is not there says nothing.
fn has_outside_alarm(host: &Host) -> Result<bool> {
    let channels = host.notify_channels();
    for name in channels.names()? {
        let Some(channel) = channels.load(&name)? else {
            continue;
        };
        if channel.enabled != "yes" || !channel.categories_are("alarm") {
            continue;
        }
        let answer = channels.ask_provider(&channel, "where")?;
        if answer.is_some_and(|answer| answer.text.trim_end_matches('\n') == "outside") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// No enabled channel outside this server carries alarms. A caller that cannot read the (root only) channel folder skips the check.
pub(super) fn notifications(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    if !host.disk_reads().is_capability_on(CAPABILITY)?
        || host.notify_channels().is_folder_unreadable()?
    {
        return Ok(Vec::new());
    }
    if has_outside_alarm(host)? {
        return Ok(Vec::new());
    }
    Ok(vec![Problem::new(
        "notify:no-outside-channel",
        "no enabled notification channel outside this server carries alarms. While the storage is locked this server is down and you will not hear about it. Add one: Notifications in the web interface, or hs notify channel add <name> --provider ntfy --secret url",
    )])
}
