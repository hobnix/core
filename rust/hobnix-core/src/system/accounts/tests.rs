use super::*;

const PASSDB: &str = "Unix username:        adminuser\nNT username:          adminuser\nAccount Flags:        [U          ]\nUser SID:             S-1-5-21-1\n---------------\nUnix username:        anna\nAccount Flags:        [DU         ]\n---------------\nUnix username:\tbob\nAccount Flags:        [U          ]\n";

#[test]
fn a_block_of_the_password_database_is_an_account_and_a_d_locks_it() {
    let names: Vec<(String, bool)> = parse_passdb(PASSDB)
        .into_iter()
        .map(|account| (account.name, account.is_enabled))
        .collect();
    assert_eq!(
        names,
        [
            ("adminuser".to_string(), true),
            ("anna".to_string(), false),
            ("bob".to_string(), true)
        ]
    );
}

#[test]
fn the_last_block_counts_without_a_closing_line_and_a_block_without_a_name_does_not() {
    let text = "Account Flags: [D]\n---\nUnix username: x\nAccount Flags: [U]";
    assert_eq!(parse_passdb(text).len(), 1);
    assert!(parse_passdb("").is_empty());
}

#[test]
fn only_groups_from_2000_to_2999_count_and_their_members_stay_as_written() {
    let text = "root:x:0:\nstaff:x:2000:anna,bob\nempty:x:2001:\nlow:x:1999:x\nhigh:x:3000:x\nbad:x:abc:x\nshort\nedge:x:2999:z\n";
    let found: Vec<(String, String)> = parse_groups(text)
        .into_iter()
        .map(|group| (group.name, group.members))
        .collect();
    assert_eq!(
        found,
        [
            ("staff".to_string(), "anna,bob".to_string()),
            ("empty".to_string(), String::new()),
            ("edge".to_string(), "z".to_string())
        ]
    );
}

#[test]
fn the_full_name_is_the_comment_up_to_its_first_comma() {
    assert_eq!(
        parse_full_name("anna:x:2000:100:Anna A,,,:/var/empty:/nologin"),
        "Anna A"
    );
    assert_eq!(parse_full_name("bob:x:2001:100::/var/empty:/nologin"), "");
    assert_eq!(parse_full_name("short:x"), "");
}
