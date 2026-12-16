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
        ..FakeParts::default()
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

mod list {
    use super::*;
    use crate::system::Switch;
    use std::collections::BTreeMap;

    fn rows(parts: FakeParts) -> String {
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(crate::system::fake::FakeScripts::default()),
        )
        .with_parts(Box::new(parts));
        let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
        let operation = find("parts list").expect("the operation");
        let answer = operation
            .call(&requester, &serde_json::json!({}), &host)
            .expect("lines");
        answer.sys_lines().to_string()
    }

    fn part(name: &str, module_file: bool, capability: &str) -> PartFolder {
        folder(name, module_file, None, Some(capability))
    }

    #[test]
    fn a_part_is_a_line_of_name_state_kind_module_switch_and_title() {
        let parts = FakeParts {
            folders: vec![
                part("metrics", true, "title = \"Metrics (Prometheus)\"\n"),
                part("games", false, "title = \"Game PCs\"\nextension = true\n"),
                part("edge-mail", false, "title = \"Edge mail\"\n"),
                folder(
                    "cappkg",
                    false,
                    Some("kind = \"capability\"\ntitle = \"Cap pkg\"\nmodule = \"module.nix\"\n"),
                    None,
                ),
            ],
            built: Some("metrics\n".to_string()),
            ..FakeParts::default()
        };
        assert_eq!(
            rows(parts),
            "cappkg\toff\tpart\tyes\tyes\tCap pkg\n\
             edge-mail\toff\tpart\tno\tno\tEdge mail\n\
             games\toff\textension\tno\tyes\tGame PCs\n\
             metrics\ton\tpart\tyes\tyes\tMetrics (Prometheus)\n"
        );
    }

    #[test]
    fn the_title_is_between_the_first_and_the_last_quote_of_the_first_title_line() {
        let titles = [
            ("title = \"A \\\"b\\\" c\"  \n", "A \\\"b\\\" c"),
            ("title=\"x\"\ntitle = \"y\"\n", "x"),
            ("title = \"\"\n", "t"),
            ("title = \"a\tb\"\n", "a b"),
            ("title = x\n", "t"),
            ("# title = \"x\"\nname = \"t\"\n", "t"),
        ];
        for (manifest, expected) in titles {
            let found = rows(FakeParts {
                folders: vec![part("t", false, manifest)],
                ..FakeParts::default()
            });
            assert_eq!(
                found,
                format!("t\toff\tpart\tno\tyes\t{expected}\n"),
                "{manifest:?}"
            );
        }
    }

    #[test]
    fn what_switches_a_part_on_is_the_list_of_the_system_the_list_switched_on_or_a_setting() {
        let tables = |name: &str, settings: &[&str]| Switch {
            name: name.to_string(),
            settings: settings.iter().map(|key| (*key).to_string()).collect(),
        };
        let parts = FakeParts {
            folders: ["built", "now", "off", "implied", "falsy", "unset", "plain"]
                .map(|name| part(name, false, ""))
                .to_vec(),
            built: Some("built\noff\n".to_string()),
            overlay_on: Some("now\n".to_string()),
            overlay_off: Some("off\n".to_string()),
            switches: vec![
                tables("implied", &["missing", "dashboard"]),
                tables("falsy", &["a", "b", "c"]),
                tables("unset", &["missing"]),
            ],
            settings: BTreeMap::from([
                ("dashboard".to_string(), "true".to_string()),
                ("a".to_string(), String::new()),
                ("b".to_string(), "false".to_string()),
                ("c".to_string(), "0".to_string()),
            ]),
            ..FakeParts::default()
        };
        let states: Vec<String> = rows(parts)
            .lines()
            .map(|line| line.split('\t').take(2).collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            states,
            [
                "built on",
                "falsy off",
                "implied on",
                "now on",
                "off off",
                "plain off",
                "unset off"
            ]
        );
    }

    #[test]
    fn the_first_folder_of_a_name_counts_and_a_folder_without_a_manifest_or_a_good_name_is_left_out()
     {
        let parts = FakeParts {
            folders: vec![
                part("dup", false, "title = \"first\"\n"),
                part("dup", true, "title = \"second\"\n"),
                folder("bare", true, None, None),
                folder("recipe", false, Some("kind = \"recipe\"\n"), None),
                part("Bad", false, ""),
            ],
            ..FakeParts::default()
        };
        assert_eq!(rows(parts), "dup\toff\tpart\tno\tyes\tfirst\n");
    }
}
