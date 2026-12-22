//! The local back end: a server without a domain (scripts/lib/users-local.sh). A user is an account of the Samba password database; a
//! group is a Unix group with an id of 2000 to 2999.

use super::ldif::Want;
use crate::Result;
use crate::system::Host;

/// The lines `name<TAB>members` of the groups, before they are sorted.
pub(super) fn groups(host: &Host) -> Result<Vec<String>> {
    Ok(host
        .accounts()
        .shared_groups()?
        .into_iter()
        .map(|group| format!("{}\t{}", group.name, group.members))
        .collect())
}

/// The lines `name<TAB>full name<TAB>state<TAB>groups` of the accounts, before they are sorted. The groups of an account are those of
/// the sorted list (`_ul_groups`) that name it among their members.
pub(super) fn users(host: &Host) -> Result<Vec<String>> {
    let accounts = host.accounts();
    let mut shared = accounts.shared_groups()?;
    shared.sort_by(|first, second| {
        let key = |name: &str| {
            name.bytes()
                .map(|byte| byte.to_ascii_uppercase())
                .collect::<Vec<u8>>()
        };
        key(&first.name).cmp(&key(&second.name))
    });
    let mut lines = Vec::new();
    for account in accounts.passdb()? {
        let full = accounts.full_name(&account.name)?;
        let state = if account.is_enabled {
            "enabled"
        } else {
            "disabled"
        };
        let mut member_of = String::new();
        for group in &shared {
            if group
                .members
                .split(',')
                .any(|member| member == account.name)
                && !group.members.is_empty()
            {
                if !member_of.is_empty() {
                    member_of.push(',');
                }
                member_of.push_str(&group.name);
            }
        }
        lines.push(format!("{}\t{full}\t{state}\t{member_of}", account.name));
    }
    Ok(lines)
}

/// What `want` asks for.
pub(super) fn lines(host: &Host, want: Want) -> Result<Vec<String>> {
    match want {
        Want::Users => users(host),
        Want::Groups => groups(host),
    }
}
