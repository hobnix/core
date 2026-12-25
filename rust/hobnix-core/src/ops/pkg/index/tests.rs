use super::*;
use crate::system::fake::FakePackages;

fn lines(index_state: Option<&str>) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        index_state: index_state.map(str::to_string),
        ..FakePackages::default()
    }));
    PkgIndex::read(&NoInput, &host)
        .expect("an answer")
        .sys_lines()
}

#[test]
fn the_file_is_answered_as_it_is() {
    assert_eq!(
        lines(Some("repo\tofficial\nerror\t-\n")),
        "repo\tofficial\nerror\t-\n"
    );
}

#[test]
fn no_file_gives_no_line() {
    assert_eq!(lines(None), "");
}
