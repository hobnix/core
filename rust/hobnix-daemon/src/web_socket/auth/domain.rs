//! The domain questions of web-serve.py `Auth` and `App._token_owner`: group membership through `wbinfo`, whether a domain controller
//! answers, and the role a person has now. They feed the [`OwnerRoleCache`](hobnix_core::auth::OwnerRoleCache) of domain sessions.

use super::AuthSettings;
use hobnix_core::auth::{Resolver, Role, Verdict};
use hobnix_core::system::{Config, run_with_stdin};
use std::time::Duration;

/// How long one `wbinfo` call may take.
const WBINFO_TIME: Duration = Duration::from_secs(10);

/// The groups of the three roles, read at each check.
#[derive(Debug, Clone)]
pub struct Groups {
    /// The admin group.
    pub admin: String,
    /// The app-manager group.
    pub manager: String,
    /// The viewer group.
    pub viewer: String,
}

/// `wbinfo` with `args`: its exit code and output; None when it could not run.
fn wbinfo(config: &Config, settings: &AuthSettings, args: &[&str]) -> Option<(i32, String)> {
    let output = run_with_stdin(config, &settings.wbinfo, args, None, WBINFO_TIME).ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Some((output.code.unwrap_or(-1), text))
}

/// True when `user` is in `group` (`wbinfo --group-info` gives the gid, `wbinfo -r` the gids of the user).
pub fn in_group(config: &Config, settings: &AuthSettings, user: &str, group: &str) -> bool {
    let workgroup = &settings.workgroup;
    let Some((0, info)) = wbinfo(
        config,
        settings,
        &["--group-info", &format!("{workgroup}\\{group}")],
    ) else {
        return false;
    };
    let parts: Vec<&str> = info.trim().split(':').collect();
    let Some(gid) = parts.get(2).filter(|gid| {
        parts.len() >= 3 && !gid.is_empty() && gid.bytes().all(|byte| byte.is_ascii_digit())
    }) else {
        return false;
    };
    matches!(wbinfo(config, settings, &["-r", &format!("{workgroup}\\{user}")]),
        Some((0, gids)) if gids.split_whitespace().any(|have| have == *gid))
}

/// True when winbind reaches a domain controller (`wbinfo -t`) and the storage is open.
pub fn reachable(config: &Config, settings: &AuthSettings, locked: bool) -> bool {
    !locked && matches!(wbinfo(config, settings, &["-t"]), Some((0, _)))
}

/// The highest role the domain groups of `user` give, None when they give none (a missing group gives nothing).
pub fn role(config: &Config, settings: &AuthSettings, groups: &Groups, user: &str) -> Option<Role> {
    if in_group(config, settings, user, &groups.admin) {
        Some(Role::Admin)
    } else if in_group(config, settings, user, &groups.manager) {
        Some(Role::AppManager)
    } else if in_group(config, settings, user, &groups.viewer) {
        Some(Role::Viewer)
    } else {
        None
    }
}

/// The resolver of `App._token_owner`: an owner is `WORKGROUP_user` (the audit form) for the domain, the local admin for `local`.
#[derive(Debug)]
pub struct DomainResolver<'a> {
    /// The configuration the helpers are found with.
    pub config: &'a Config,
    /// The sign-in values.
    pub settings: &'a AuthSettings,
    /// The groups now.
    pub groups: &'a Groups,
    /// Whether the storage is locked.
    pub locked: bool,
}

impl Resolver for DomainResolver<'_> {
    fn resolve(&mut self, owner: &str, realm: &str) -> Verdict {
        if realm == "local" {
            return if owner == self.settings.local_user {
                Verdict::Role(Role::Admin)
            } else {
                Verdict::Gone
            };
        }
        let workgroup = &self.settings.workgroup;
        let prefix = format!("{workgroup}_");
        let user = owner
            .strip_prefix(&prefix)
            .filter(|_| !workgroup.is_empty())
            .unwrap_or(owner);
        if workgroup.is_empty() || !super::is_user_name(user) {
            return Verdict::Gone;
        }
        match role(self.config, self.settings, self.groups, user) {
            Some(role) => Verdict::Role(role),
            None if reachable(self.config, self.settings, self.locked) => Verdict::Gone,
            None => Verdict::Down,
        }
    }
}
