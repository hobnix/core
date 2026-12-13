use super::*;

#[test]
fn a_domain_is_left_out_of_a_name() {
    assert_eq!(without_domain("HOME\\ann"), "ann");
    assert_eq!(without_domain("A\\B\\bob"), "bob");
    assert_eq!(without_domain("plain"), "plain");
}

#[test]
fn the_first_field_of_a_pdbedit_line_is_the_user() {
    assert_eq!(first_field("ann:1000:Ann Example"), "ann");
    assert_eq!(first_field("whole line"), "whole line");
}

#[test]
fn only_the_groups_with_an_id_of_2000_to_2999_are_listed() {
    let text = "root:x:0:\nfamily:x:2000:ann\nkids:x:2999:\nother:x:3000:\nlow:x:1999:\nbroken\nname:x:abc:\n";
    assert_eq!(shared_groups(text), ["family", "kids"]);
}

#[test]
fn a_partition_and_a_world_wide_name_are_not_listed() {
    assert!(is_listed_disk("ata-DISK_123"));
    assert!(!is_listed_disk("ata-DISK_123-part1"));
    assert!(!is_listed_disk("ata-DISK_123-part"));
    assert!(!is_listed_disk("wwn-0x5000"));
    assert!(is_listed_disk("ata-part-x"));
    assert!(is_listed_disk("nvme-eui.001-partition"));
}

#[test]
fn the_lines_of_an_output_have_no_empty_one() {
    assert_eq!(lines("a\n\nb\n"), ["a", "b"]);
}
