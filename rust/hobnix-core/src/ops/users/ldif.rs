//! The directory of the domain, read from two `ldbsearch` answers as `directory()` of scripts/manage-users.sh reads them: the LDIF is
//! unfolded (a line that starts with a space continues the line before), a value after `::` is base64, and the awk program that follows
//! the text is done here step by step, with its habits: a record without a name is dropped but leaves its other values for the next
//! record; the primary group 513 is compared as text.

use std::collections::HashMap;

/// What the lines of the answer are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    Users,
    Groups,
}

/// The accounts the domain needs for itself, which nobody manages by hand.
fn is_skipped_user(lower_name: &str) -> bool {
    matches!(lower_name, "krbtgt" | "guest") || lower_name.starts_with("dns-")
}

/// The groups the domain needs for itself (the pattern of the awk program, a part of the name is enough).
const SKIPPED_GROUPS: [&str; 13] = [
    "rodc",
    "read-only domain",
    "cert publishers",
    "ras and ias",
    "dnsadmins",
    "dnsupdateproxy",
    "schema admins",
    "enterprise",
    "group policy",
    "domain controllers",
    "domain computers",
    "domain guests",
    "protected users",
];

/// The text of the two answers as one stream: the people, the marker, the groups.
fn stream(people: &str, groups: &str) -> String {
    format!("{people}# groups\n{groups}")
}

/// `sed -e ':a' -e '$!N' -e 's/\n //' -e 'ta' -e 'P' -e 'D'`: a line that starts with a space is the end of the line before.
pub(super) fn unfolded(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        match (line.strip_prefix(' '), lines.last_mut()) {
            (Some(rest), Some(previous)) => previous.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    // the text ends with a line end: the empty piece after it is no line
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// One value of the six base64 digits of `base64 -d`: the decoded bytes of the groups of four that are good, up to the first bad one.
pub(super) fn base64_decoded(text: &str) -> Vec<u8> {
    let digit = |character: u8| -> Option<u32> {
        match character {
            b'A'..=b'Z' => Some(u32::from(character - b'A')),
            b'a'..=b'z' => Some(u32::from(character - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(character - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut decoded = Vec::new();
    for group in text.as_bytes().chunks(4) {
        let padding = group.iter().rev().take_while(|byte| **byte == b'=').count();
        let body = group
            .get(..group.len().saturating_sub(padding))
            .unwrap_or_default();
        let digits: Option<Vec<u32>> = body.iter().map(|byte| digit(*byte)).collect();
        let Some(digits) = digits else { break };
        if group.len() != 4 || padding > 2 {
            break;
        }
        let shift = 6 * u32::try_from(padding).unwrap_or(0);
        let bits = digits.iter().fold(0_u32, |all, six| (all << 6) | six) << shift;
        let [_, first, second, third] = bits.to_be_bytes();
        decoded.extend([first, second, third].iter().take(3 - padding));
    }
    decoded
}

/// `base64 -w0`: the bytes as base64 with padding, on one line.
pub(super) fn base64_encoded(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let [first, second, third] =
            [0, 1, 2].map(|at| u32::from(group.get(at).copied().unwrap_or(0)));
        let bits = (first << 16) | (second << 8) | third;
        for (at, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            // a group of one byte has two digits, a group of two bytes three; the rest is padding
            let is_digit = at <= group.len();
            let six = usize::try_from((bits >> shift) & 63).unwrap_or(0);
            text.push(if is_digit {
                char::from(DIGITS.get(six).copied().unwrap_or(b'A'))
            } else {
                '='
            });
        }
    }
    text
}

/// `val` of the awk program: the value of `attr: value` or of `attr:: base64` (decoded, its first line).
pub(super) fn value_of(line: &str) -> String {
    let Some(colon) = line.find(':') else {
        return String::new();
    };
    let after = line.get(colon + 1..).unwrap_or_default();
    if let Some(encoded) = after.strip_prefix(':') {
        let bytes = base64_decoded(encoded.get(1..).unwrap_or_default());
        let text = String::from_utf8_lossy(&bytes).into_owned();
        return text.split('\n').next().unwrap_or_default().to_string();
    }
    after.get(1..).unwrap_or_default().to_string()
}

/// `^dn::? ` and `^member::? `: the name, one colon or two, a space.
fn has_attribute(line: &str, name: &str) -> bool {
    line.strip_prefix(name)
        .is_some_and(|rest| rest.starts_with(": ") || rest.starts_with(":: "))
}

/// The record the awk program is collecting.
#[derive(Default)]
struct Record {
    dn: String,
    name: String,
    full: String,
    account_control: String,
    primary_group: String,
    members: String,
}

struct User {
    name: String,
    full: String,
    account_control: String,
    primary_group: String,
}

struct Group {
    name: String,
    dn: String,
    members: String,
}

#[derive(Default)]
struct Directory {
    users: Vec<User>,
    groups: Vec<Group>,
    /// The lower-cased dn of a user, by the user's name.
    by_dn: HashMap<String, String>,
}

impl Directory {
    /// `flush_record`: a record with a name is kept as a user or a group; one without is dropped, and only its dn is cleared.
    fn flush(&mut self, record: &mut Record, is_group: bool) {
        if record.name.is_empty() {
            record.dn.clear();
            return;
        }
        let name = record.name.clone();
        if is_group {
            self.groups.push(Group {
                name,
                dn: record.dn.clone(),
                members: record.members.clone(),
            });
        } else {
            self.by_dn.insert(record.dn.to_lowercase(), name.clone());
            self.users.push(User {
                name,
                full: record.full.clone(),
                account_control: record.account_control.clone(),
                primary_group: record.primary_group.clone(),
            });
        }
        *record = Record::default();
    }
}

fn read(lines: &[String]) -> Directory {
    let mut directory = Directory::default();
    let (mut record, mut is_group) = (Record::default(), false);
    for line in lines {
        if line == "# groups" {
            directory.flush(&mut record, is_group);
            is_group = true;
        } else if has_attribute(line, "dn") {
            directory.flush(&mut record, is_group);
            record.dn = value_of(line);
        } else if line.starts_with("sAMAccountName") {
            record.name = value_of(line);
        } else if line.starts_with("displayName") {
            record.full = value_of(line);
        } else if line.starts_with("userAccountControl") {
            record.account_control = value_of(line);
        } else if line.starts_with("primaryGroupID") {
            record.primary_group = value_of(line);
        } else if has_attribute(line, "member") {
            record.members.push('\n');
            record.members.push_str(&value_of(line).to_lowercase());
        }
    }
    directory.flush(&mut record, is_group);
    directory
}

/// awk's `int(text / 2) % 2` of the leading number of the text: whether bit 2 of `userAccountControl` is set.
fn is_disabled(account_control: &str) -> bool {
    let trimmed = account_control.trim_start();
    let end = trimmed
        .char_indices()
        .find(|(index, character)| {
            !(character.is_ascii_digit() || (*index == 0 && matches!(character, '-' | '+')))
        })
        .map_or(trimmed.len(), |(index, _)| index);
    let number: i64 = trimmed.get(..end).unwrap_or_default().parse().unwrap_or(0);
    (number / 2) % 2 != 0
}

fn append(list: &mut String, name: &str) {
    if !list.is_empty() {
        list.push(',');
    }
    list.push_str(name);
}

/// The lines `name<TAB>members` of the groups or `name<TAB>full<TAB>state<TAB>groups` of the users, in the order of the directory,
/// before `sort -f`.
pub(super) fn lines(people: &str, groups: &str, want: Want) -> Vec<String> {
    let directory = read(&unfolded(&stream(people, groups)));
    let mut member_of: HashMap<&str, String> = HashMap::new();
    let mut group_lines = Vec::new();
    for group in &directory.groups {
        let lower_name = group.name.to_lowercase();
        if group.dn.to_lowercase().contains("cn=builtin")
            || SKIPPED_GROUPS
                .iter()
                .any(|skipped| lower_name.contains(skipped))
        {
            continue;
        }
        let mut list = String::new();
        if !group.members.is_empty() {
            for member in group.members.split('\n') {
                if let Some(user) = directory.by_dn.get(member) {
                    append(&mut list, user);
                    append(member_of.entry(user.as_str()).or_default(), &group.name);
                }
            }
        }
        // everybody is in Domain Users through the primary group, which is not a member entry
        if group.name == "Domain Users" {
            for user in directory
                .users
                .iter()
                .filter(|user| user.primary_group == "513")
            {
                if !is_skipped_user(&user.name.to_lowercase()) {
                    append(&mut list, &user.name);
                    append(
                        member_of.entry(user.name.as_str()).or_default(),
                        &group.name,
                    );
                }
            }
        }
        group_lines.push(format!("{}\t{list}", group.name));
    }
    if want == Want::Groups {
        return group_lines;
    }
    directory
        .users
        .iter()
        .filter(|user| !is_skipped_user(&user.name.to_lowercase()))
        .map(|user| {
            let state = if is_disabled(&user.account_control) {
                "disabled"
            } else {
                "enabled"
            };
            let names = member_of.get(user.name.as_str()).map_or("", String::as_str);
            format!("{}\t{}\t{state}\t{names}", user.name, user.full)
        })
        .collect()
}
