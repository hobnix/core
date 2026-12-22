//! The texts of `pdbedit`, `getent group` and `getent passwd` as accounts, groups and names.

use super::{FIRST_GROUP_ID, LAST_GROUP_ID, PassdbAccount, SharedGroup};

/// The accounts of the text of `pdbedit -L -v`: blocks that end with a line of dashes; the name is what follows `Unix username:`, the
/// account is locked when what follows the first `[` of `Account Flags:` has a `D`.
pub(super) fn parse_passdb(text: &str) -> Vec<PassdbAccount> {
    let mut accounts = Vec::new();
    let (mut name, mut flags) = (String::new(), String::new());
    let mut emit = |account_name: &mut String, account_flags: &mut String| {
        if !account_name.is_empty() {
            accounts.push(PassdbAccount {
                name: account_name.clone(),
                is_enabled: !account_flags.contains('D'),
            });
        }
        account_name.clear();
        account_flags.clear();
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Unix username:") {
            name = rest.trim_start_matches([' ', '\t']).to_string();
        } else if line.starts_with("Account Flags:") {
            flags = line.find('[').map_or(String::new(), |at| {
                line.get(at..).unwrap_or_default().to_string()
            });
        } else if !line.is_empty() && line.chars().all(|character| character == '-') {
            emit(&mut name, &mut flags);
        }
    }
    emit(&mut name, &mut flags);
    accounts
}

/// The groups of `getent group` lines whose third field is a number from 2000 to 2999.
pub(super) fn parse_groups(text: &str) -> Vec<SharedGroup> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let id: u64 = fields.nth(1)?.trim().parse().ok()?;
            let members = fields.next().unwrap_or_default();
            (FIRST_GROUP_ID..=LAST_GROUP_ID)
                .contains(&id)
                .then(|| SharedGroup {
                    name: name.to_string(),
                    members: members.to_string(),
                })
        })
        .collect()
}

/// The comment field of a passwd line up to its first comma.
pub(super) fn parse_full_name(line: &str) -> String {
    let comment = line.split(':').nth(4).unwrap_or_default();
    comment.split(',').next().unwrap_or_default().to_string()
}
