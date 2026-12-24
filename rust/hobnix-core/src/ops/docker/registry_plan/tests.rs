use super::{RegistryRefusal, is_host, is_user};

#[test]
fn an_address_is_lowercase_letters_digits_dots_and_dashes_with_an_optional_port() {
    for good in [
        "ghcr.io",
        "a",
        "0x",
        "registry.example:5000",
        "a-b.c",
        "h:1",
        "h:65535",
    ] {
        assert!(is_host(good), "{good}");
    }
    let long = "a".repeat(100);
    assert!(is_host(&long));
    for bad in [
        "", "-x", ".x", "Bad", "a b", "h:", "h:123456", "h:1a", "a_b", "a:b:c", "ä",
    ] {
        assert!(!is_host(bad), "{bad}");
    }
    assert!(!is_host(&"a".repeat(101)));
}

#[test]
fn a_user_starts_with_a_letter_or_digit_and_has_at_most_100_characters() {
    for good in ["wolf", "a", "9", "a.b_c@d+e-f", "A"] {
        assert!(is_user(good), "{good}");
    }
    assert!(is_user(&"u".repeat(100)));
    for bad in ["", "-wolf", ".x", "a b", "a/b", "ü"] {
        assert!(!is_user(bad), "{bad}");
    }
    assert!(!is_user(&"u".repeat(101)));
}

#[test]
fn every_refusal_has_a_code_of_the_table_and_only_the_closed_vault_has_a_fix() {
    let table = include_str!("../../../../../../scripts/lib/error-codes.tsv");
    for refusal in [
        RegistryRefusal::ActionUnknown,
        RegistryRefusal::NameInvalid,
        RegistryRefusal::DockerOff,
        RegistryRefusal::UserInvalid,
        RegistryRefusal::Unknown,
        RegistryRefusal::VaultLocked,
        RegistryRefusal::ConfirmMissing,
        RegistryRefusal::ForgetFailed,
    ] {
        let row = table
            .lines()
            .find(|line| line.split('\t').next() == Some(refusal.code()));
        assert!(row.is_some(), "{}", refusal.code());
        let fix = row.and_then(|line| line.split('\t').nth(4)).unwrap_or("-");
        assert_eq!(refusal.fix().unwrap_or("-"), fix, "{}", refusal.code());
    }
}
