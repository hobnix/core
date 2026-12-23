use super::tags::tag_key;
use super::*;

#[test]
fn a_beta_tag_is_below_its_release_and_only_counts_when_allowed() {
    let release = tag_key("v1.4.0", false).expect("release");
    let beta = tag_key("v1.4.0-beta.2", true).expect("beta");
    assert!(beta < release);
    assert!(tag_key("v1.4.0-beta.2", false).is_none());
    assert!(tag_key("v1.4", false).is_none());
    assert!(tag_key("v01.4.0", false).is_none());
}

#[test]
fn an_unfetchable_commit_hides_only_its_own_entry() {
    let missing = serde_json::json!({"arr": ["abc", "no such commit"]});
    assert!(is_unfetchable(
        &missing,
        "arr",
        &serde_json::json!({"commit": "abc"})
    ));
    assert!(!is_unfetchable(
        &missing,
        "arr",
        &serde_json::json!({"commit": "def"})
    ));
    assert!(!is_unfetchable(
        &missing,
        "other",
        &serde_json::json!({"commit": "abc"})
    ));
}
