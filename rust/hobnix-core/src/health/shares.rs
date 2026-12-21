//! The check of the shares that everybody may open (scripts/health-check.sh): only in a domain, where access is per user. New shares start
//! closed there; one that lists "Everyone" was created before the domain join or opened by hand. Needs root, skipped otherwise.

use super::Problem;
use crate::Result;
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The mode of Samba in a domain.
const DOMAIN_MODE: &str = "ADS";

/// `grep -q '^ACL:S-1-1-0:ALLOWED'`: a line of the view that grants the group Everyone (`S-1-1-0`).
fn is_open(view: &str) -> bool {
    view.split('\n')
        .any(|line| line.starts_with("ACL:S-1-1-0:ALLOWED"))
}

/// Shares that are open to everyone in a domain.
pub(super) fn shares_open(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    let acls = host.share_acls();
    // `$(...)` drops the line breaks at the end
    if !acls.is_root()? || acls.security()?.trim_end_matches('\n') != DOMAIN_MODE {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    // `for s in $(...)`: split at blanks and line breaks
    for share in acls.listed_shares()?.split_whitespace() {
        if is_open(&acls.view(share)?) {
            found.push(Problem::new(
                format!("share:{share}:open"),
                format!(
                    "share {share} is open to everyone. Set who may use it: hs share {share} perm"
                ),
            ));
        }
    }
    Ok(found)
}
