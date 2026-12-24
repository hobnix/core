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
fn an_unfetchable_commit_marks_only_its_own_entry() {
    let missing = serde_json::json!({"arr": ["abc", "no such commit"]});
    let reason = |package: &str, commit: &str| {
        unavailable_reason(&missing, package, &serde_json::json!({"commit": commit}))
    };
    assert_eq!(
        reason("arr", "abc").as_deref(),
        Some("its commit could not be fetched: no such commit")
    );
    assert_eq!(reason("arr", "def"), None);
    assert_eq!(reason("other", "abc"), None);
}
