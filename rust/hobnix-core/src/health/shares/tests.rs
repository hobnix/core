use super::*;
use crate::system::fake::FakeShareAcls;

fn found(acls: FakeShareAcls) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_share_acls(Box::new(acls));
    shares_open(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

fn domain(views: &[(&str, &str)]) -> FakeShareAcls {
    FakeShareAcls {
        is_root: true,
        security: "ADS\n".to_string(),
        shares: views
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join("\n"),
        views: views
            .iter()
            .map(|(name, view)| ((*name).to_string(), (*view).to_string()))
            .collect(),
    }
}

#[test]
fn a_share_that_grants_everyone_is_open() {
    let problems = found(domain(&[
        ("media", "ACL:S-1-1-0:ALLOWED/0x0/FULL\n"),
        ("docs", "ACL:S-1-5-21-1-513:ALLOWED/0x0/FULL\n"),
        ("old", "x\nACL:S-1-1-0:ALLOWED/0x0/READ"),
        ("denied", "ACL:S-1-1-0:DENIED/0x0/FULL\n"),
        ("indented", " ACL:S-1-1-0:ALLOWED/0x0/FULL\n"),
    ]));
    assert_eq!(
        problems,
        [
            (
                "share:media:open".to_string(),
                "share media is open to everyone. Set who may use it: hs share media perm"
                    .to_string()
            ),
            (
                "share:old:open".to_string(),
                "share old is open to everyone. Set who may use it: hs share old perm".to_string()
            ),
        ]
    );
}

#[test]
fn nothing_is_said_outside_a_domain_or_without_root() {
    let open = [("media", "ACL:S-1-1-0:ALLOWED/0x0/FULL\n")];
    assert!(
        found(FakeShareAcls {
            is_root: false,
            ..domain(&open)
        })
        .is_empty()
    );
    assert!(
        found(FakeShareAcls {
            security: "USER\n".to_string(),
            ..domain(&open)
        })
        .is_empty()
    );
    assert!(
        found(FakeShareAcls {
            security: String::new(),
            ..domain(&open)
        })
        .is_empty()
    );
}

#[test]
fn the_names_are_split_at_blanks_as_the_shell_does() {
    let acls = FakeShareAcls {
        shares: "a b\tc\n\n".to_string(),
        views: [("a".to_string(), "ACL:S-1-1-0:ALLOWED/0/F".to_string())].into(),
        ..domain(&[])
    };
    assert_eq!(found(acls).len(), 1);
}
