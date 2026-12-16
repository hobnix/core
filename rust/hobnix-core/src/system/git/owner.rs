//! Who `git` runs as: the owner of the checkout, when this process is root and the owner is not.

use crate::system::process::RunAs;

/// The home of an owner that the table of users does not have.
pub(super) const NO_HOME: &str = "/nonexistent";

/// The effective user of the lines of `/proc/self/status` (`Uid:` real, effective, saved and file system user).
pub(super) fn effective_user(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// Who `git` runs as: nobody else when this process is not root or the folder belongs to root; else the owner of the folder, with the group
/// and the home folder of the table of users, or the group of the folder and no home when the table does not have it.
pub(super) fn identity(
    own: u32,
    owner: u32,
    folder_group: u32,
    passwd: &str,
) -> Option<(RunAs, String)> {
    if own != 0 || owner == 0 {
        return None;
    }
    let entry = passwd.lines().find_map(|line| passwd_entry(line, owner));
    let (group, home) = entry.unwrap_or((None, NO_HOME.to_string()));
    Some((
        RunAs {
            uid: owner,
            gid: group.unwrap_or(folder_group),
        },
        if home.is_empty() {
            NO_HOME.to_string()
        } else {
            home
        },
    ))
}

/// The group and the home folder of a line of the table of users when it is the line of `user`.
fn passwd_entry(line: &str, user: u32) -> Option<(Option<u32>, String)> {
    let fields: Vec<&str> = line.split(':').collect();
    if fields.get(2)?.parse::<u32>().ok()? != user {
        return None;
    }
    Some((
        fields.get(3)?.parse::<u32>().ok(),
        fields.get(5)?.to_string(),
    ))
}
