use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::{FakeMachine, FakeParts};

fn folder(
    name: &str,
    module_file: bool,
    package: Option<&str>,
    capability: Option<&str>,
) -> PartFolder {
    PartFolder {
        name: name.to_string(),
        has_module_file: module_file,
        capability_toml: capability.map(str::to_string),
        package_toml: package.map(str::to_string),
    }
}

fn pending(machine: Option<&str>, built: Option<&str>, folders: Vec<PartFolder>) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        ..FakeMachine::default()
    }))
    .with_parts(Box::new(FakeParts {
        folders,
        built: built.map(str::to_string),
    }));
    let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
    let operation = find("parts pending").expect("the operation");
    let answer = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines");
    answer.sys_lines().to_string()
}

const ON: &str = "capabilities = [\"metrics\", \"games\"]\n";

#[test]
fn a_part_switched_on_and_not_built_waits() {
    let folders = vec![
        folder("metrics", true, None, None),
        folder("games", false, None, Some("")),
    ];
    assert_eq!(pending(Some(ON), None, folders.clone()), "metrics\ton\n");
    assert_eq!(pending(Some(ON), Some("metrics\n"), folders.clone()), "");
    assert_eq!(pending(Some("capabilities = []\n"), None, folders), "");
}

#[test]
fn a_part_without_a_module_an_edge_part_and_a_bad_name_never_wait() {
    let folders = vec![
        folder("edge-mail", true, None, None),
        folder("Metrics", true, None, None),
        folder("1metrics", true, None, None),
        folder(&"a".repeat(32), true, None, None),
    ];
    let machine = "capabilities = [\"edge-mail\", \"Metrics\", \"1metrics\", \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"]\n";
    assert_eq!(pending(Some(machine), None, folders), "");
    let longest = "a".repeat(31);
    let only_longest = vec![folder(&longest, true, None, None)];
    assert_eq!(
        pending(
            Some(&format!("capabilities = [\"{longest}\"]\n")),
            None,
            only_longest
        ),
        format!("{longest}\ton\n")
    );
}

#[test]
fn a_capability_package_brings_a_module_in_its_package_toml() {
    let package = "kind = \"capability\"\nmodule = \"module.nix\"\n";
    let spaced = "kind\t=  \"capability\"\nmodule=\"x\"\n";
    let machine = "capabilities = [\"cap\", \"spaced\", \"nomodule\", \"recipe\", \"both\"]\n";
    let folders = vec![
        folder("cap", false, Some(package), None),
        folder("spaced", false, Some(spaced), None),
        folder("nomodule", false, Some("kind = \"capability\"\n"), None),
        folder(
            "recipe",
            false,
            Some("kind = \"recipe\"\nmodule = \"x\"\n"),
            None,
        ),
        // a capability.toml next to it: the package is an extension folder, its module counts only as module.nix
        folder("both", false, Some(package), Some("name = \"both\"\n")),
    ];
    assert_eq!(
        pending(Some(machine), None, folders),
        "cap\ton\nspaced\ton\n"
    );
}

#[test]
fn the_first_folder_of_a_name_counts_and_the_lines_are_sorted_by_name() {
    let folders = vec![
        folder("zeta", true, None, None),
        folder("alpha", true, None, None),
        folder("a-b", true, None, None),
        folder("alpha", true, None, None),
    ];
    let machine = "capabilities = [\"zeta\", \"alpha\", \"a-b\"]\n";
    assert_eq!(
        pending(Some(machine), None, folders),
        "a-b\ton\nalpha\ton\nzeta\ton\n"
    );
}

#[test]
fn what_machine_get_prints_is_what_is_matched() {
    let folders = vec![folder("metrics", true, None, None)];
    // a single text, a file saved on Windows, a file that does not parse, no file and no key
    assert_eq!(
        pending(Some("capabilities = \"metrics\"\n"), None, folders.clone()),
        "metrics\ton\n"
    );
    assert_eq!(
        pending(
            Some("capabilities = [\"metrics\"]\r\n"),
            None,
            folders.clone()
        ),
        "metrics\ton\n"
    );
    assert_eq!(pending(Some("not toml [[[\n"), None, folders.clone()), "");
    assert_eq!(pending(None, None, folders.clone()), "");
    assert_eq!(
        pending(Some("hostName = \"hs\"\n"), None, folders.clone()),
        ""
    );
    // a name has to be the whole line
    assert_eq!(
        pending(Some("capabilities = [\"metrics2\"]\n"), None, folders),
        ""
    );
}
