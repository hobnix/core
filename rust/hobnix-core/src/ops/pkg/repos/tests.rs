use super::*;
use crate::system::RepositoryFiles;
use crate::system::fake::FakePackages;

fn lines(defaults: Option<&str>, added: Option<&str>) -> Result<String> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        repositories: RepositoryFiles {
            defaults: defaults.map(str::to_string),
            added: added.map(str::to_string),
        },
        ..FakePackages::default()
    }));
    PkgRepos::read(&NoInput, &host).map(|rows| rows.sys_lines())
}

const OFFICIAL: &str = "[[repo]]\nname = \"official\"\nurl = \"https://x/official\"\n";

#[test]
fn a_default_and_an_added_repository() {
    let added = "[[repo]]\nname = \"mine\"\nurl = \"/srv/mine\"\nunsigned = true\n";
    assert_eq!(
        lines(Some(OFFICIAL), Some(added)).expect("read"),
        "official\thttps://x/official\tsigned\tdefault\nmine\t/srv/mine\tunsigned\tadded\n"
    );
}

#[test]
fn a_name_keeps_its_place_and_takes_the_last_row() {
    let added = "[[repo]]\nname = \"official\"\nurl = \"/other\"\n";
    assert_eq!(
        lines(Some(OFFICIAL), Some(added)).expect("read"),
        "official\t/other\tsigned\tadded\n"
    );
}

#[test]
fn python_truth_decides_unsigned() {
    let added = "[[repo]]\nname = \"a\"\nurl = \"u\"\nunsigned = 0\n\n[[repo]]\nname = \"b\"\nurl = \"u\"\nunsigned = \"no\"\n";
    assert_eq!(
        lines(None, Some(added)).expect("read"),
        "a\tu\tsigned\tadded\nb\tu\tunsigned\tadded\n"
    );
}

#[test]
fn missing_files_and_a_broken_added_file_say_nothing() {
    assert_eq!(lines(None, None).expect("read"), "");
    assert_eq!(
        lines(Some(OFFICIAL), Some("[[repo"))
            .expect("read")
            .lines()
            .count(),
        1
    );
}

#[test]
fn a_broken_default_file_or_a_row_without_a_name_stops() {
    assert!(lines(Some("[[repo"), None).is_err());
    assert!(lines(Some("[[repo]]\nurl = \"u\"\n"), None).is_err());
}
