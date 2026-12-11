//! Who may connect: the user of the web role, by its uid in `/etc/passwd` (#1429 Q7: the uid is not fixed in Nix, so it is read once
//! at start). Its primary group is the group of the socket (web-units.nix: user and group `hobnix-web`).

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// The most of the account list that is read.
const READ_LIMIT: u64 = 1 << 20;

/// The ids of the web role's account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebUser {
    /// The only uid that may connect.
    pub uid: u32,
    /// The group of the socket and its folder.
    pub gid: u32,
}

/// The ids of `name` in the account list at `passwd`; None when the list has no such line.
///
/// # Errors
/// When the list cannot be read.
pub fn find_user(passwd: &Path, name: &str) -> io::Result<Option<WebUser>> {
    let mut bytes = Vec::new();
    File::open(passwd)?
        .take(READ_LIMIT)
        .read_to_end(&mut bytes)?;
    Ok(parse(&String::from_utf8_lossy(&bytes), name))
}

/// The ids of `name` in the text of an account list (`name:password:uid:gid:...`), the first line of that name.
fn parse(text: &str, name: &str) -> Option<WebUser> {
    text.lines().find_map(|line| {
        let mut fields = line.split(':');
        if fields.next()? != name {
            return None;
        }
        let _password = fields.next()?;
        let uid = fields.next()?.parse().ok()?;
        let gid = fields.next()?.parse().ok()?;
        Some(WebUser { uid, gid })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "root:x:0:0:System administrator:/root:/bin/sh\n\
        hobnix-webx:x:5:5::/var/empty:/bin/false\n\
        hobnix-web:x:991:987:Hobnix web interface (no root):/var/empty:/run/current-system/sw/bin/nologin\n\
        hobnix-web:x:1:1::/:/bin/false\n";

    #[test]
    fn the_first_line_of_exactly_that_name_gives_the_ids() {
        assert_eq!(
            parse(LIST, "hobnix-web"),
            Some(WebUser { uid: 991, gid: 987 })
        );
    }

    #[test]
    fn a_missing_name_and_a_broken_line_give_none() {
        assert_eq!(parse(LIST, "hobnix"), None);
        assert_eq!(
            parse("hobnix-web:x:abc:1::/:/bin/false\n", "hobnix-web"),
            None
        );
        assert_eq!(parse("hobnix-web:x\n", "hobnix-web"), None);
        assert_eq!(parse("", "hobnix-web"), None);
    }

    #[test]
    fn a_missing_list_is_an_error() {
        assert!(find_user(Path::new("/nonexistent/passwd"), "hobnix-web").is_err());
    }
}
