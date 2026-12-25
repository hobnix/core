use super::*;
use crate::system::PackageFile;
use crate::system::fake::FakePackages;

fn file(text: &str) -> PackageFile {
    PackageFile {
        commands: None,
        path: "package.toml".to_string(),
        text: text.to_string(),
    }
}

fn host(manifests: &[&str], installed: Option<&str>) -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        manifests: manifests.iter().map(|text| file(text)).collect(),
        installed: installed.map(str::to_string),
        ..FakePackages::default()
    }))
}

fn lines(manifests: &[&str], installed: Option<&str>) -> Result<String> {
    PkgList::read(&NoInput, &host(manifests, installed)).map(|rows| rows.sys_lines())
}

#[test]
fn a_package_is_one_line_with_its_defaults() {
    let answer = lines(
        &["name = \"a\"\nkind = \"recipe\"\nversion = \"1.0.0\"\n"],
        None,
    );
    assert_eq!(answer.expect("read"), "a\trecipe\t1.0.0\t-\tgeneric\t\n");
}

#[test]
fn the_applied_version_and_the_title_are_shown() {
    let manifest = "name = \"a\"\nkind = \"extension\"\nversion = \"2.0.0\"\naudience = \"personal\"\ntitle = \"Äpp\"\n";
    let installed = "[package.a]\nversion = \"1.5.0\"\napplied = \"1.5.0\"\n";
    assert_eq!(
        lines(&[manifest], Some(installed)).expect("read"),
        "a\textension\t2.0.0\t1.5.0\tpersonal\tÄpp\n"
    );
}

#[test]
fn an_installed_file_that_does_not_parse_says_nothing() {
    let manifest = "name = \"a\"\nkind = \"recipe\"\nversion = \"1\"\n";
    assert_eq!(
        lines(&[manifest], Some("[package")).expect("read"),
        "a\trecipe\t1\t-\tgeneric\t\n"
    );
}

#[test]
fn a_manifest_without_a_version_stops_the_list() {
    assert!(lines(&["name = \"a\"\nkind = \"recipe\"\n"], None).is_err());
    assert!(lines(&["name = "], None).is_err());
}

#[test]
fn a_field_that_is_no_text_stops_the_list() {
    assert!(lines(&["name = \"a\"\nkind = \"recipe\"\nversion = 1\n"], None).is_err());
}

#[test]
fn nothing_installed_is_no_line() {
    assert_eq!(lines(&[], None).expect("read"), "");
}
