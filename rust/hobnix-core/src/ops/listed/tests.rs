use super::{ListedKind, ListedOrigin, list};
use crate::ops::{Role, all};
use crate::system::fake::{FakeKernel, FakePackages, FakeParts, FakeScripts, FakeSystemd};
use crate::system::{Host, PackageFile};

const HEAD: &str = "name = \"demo\"\nversion = \"1.2.0\"\n";
const DECLARED: &str = "[[operation]]\nname = \"demo status\"\nsummary = \"Show it\"\nsummary_de = \"Anzeigen\"\n\
                        kind = \"read\"\nrole = \"viewer\"\ncallers = [\"cli\", \"web\"]\nrun = \"status.sh\"\n";
const ROWS: &str = "# comment\n\
                    sys\tsys ext demo world plan\tx.sh\t-\tPlan it\t-\tchanges\n\
                    sys\tsys ext demo world start\tx.sh\t-\tStart it\t-\tchanges\n\
                    sys\tsys ext demo status\tx.sh\t-\tOld status\t-\treads\n\
                    sys\tsys ext demo list\tx.sh\t-\tList\t-\treads\n\
                    user\text demo hello\tx.sh\t-\tHello\t-\t-\n";

fn file(text: String, commands: Option<&str>) -> PackageFile {
    PackageFile {
        path: "packages/demo/package.toml".to_string(),
        text,
        commands: commands.map(str::to_string),
    }
}

fn packages(manifests: Vec<PackageFile>, installed: Option<&str>) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        manifests,
        installed: installed.map(str::to_string),
        ..FakePackages::default()
    }))
    .with_parts(Box::new(FakeParts::default()))
}

const APPLIED: Option<&str> = Some("[package.demo]\nversion = \"1.2.0\"\n");

fn of_packages(host: &Host) -> Vec<super::Listed> {
    let mut entries = list(host).expect("the list");
    entries.drain(..all().len());
    entries
}

#[test]
fn the_list_starts_with_every_operation_of_the_core() {
    let host = packages(Vec::new(), None);
    let entries = list(&host).expect("the list");
    assert_eq!(entries.len(), all().len());
    assert!(
        entries
            .iter()
            .all(|entry| entry.origin == ListedOrigin::Core)
    );
}

#[test]
fn a_package_that_is_on_adds_its_operations_and_its_sys_rows() {
    let host = packages(vec![file(format!("{HEAD}{DECLARED}"), Some(ROWS))], APPLIED);
    let entries = of_packages(&host);
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    // the declared one wins over the row of the same name, plan and start are one change, a user row is no operation
    assert_eq!(names, ["demo status", "demo world", "demo list"]);
    assert_eq!(entries[0].role, Role::Viewer);
    assert_eq!(entries[0].summary_de.as_deref(), Some("Anzeigen"));
    assert!(entries[0].declared.is_some());
    assert_eq!(entries[1].kind, ListedKind::Change);
    assert_eq!(entries[1].role, Role::Admin);
    assert_eq!(
        entries[1].origin,
        ListedOrigin::Legacy {
            package: "demo".to_string(),
            version: "1.2.0".to_string()
        }
    );
    assert_eq!(entries[2].kind, ListedKind::Read);
}

#[test]
fn a_package_that_is_off_adds_nothing() {
    let host = packages(vec![file(format!("{HEAD}{DECLARED}"), Some(ROWS))], None);
    assert!(of_packages(&host).is_empty());
}

#[test]
fn an_unknown_key_drops_the_package() {
    let text = format!("{HEAD}{DECLARED}shell = true\n");
    let host = packages(vec![file(text, Some(ROWS))], APPLIED);
    assert!(of_packages(&host).is_empty());
}

#[test]
fn a_capability_of_the_built_system_is_on() {
    let host = packages(vec![file(format!("{HEAD}{DECLARED}"), None)], None).with_parts(Box::new(
        FakeParts {
            built: Some("demo\n".to_string()),
            ..FakeParts::default()
        },
    ));
    assert_eq!(of_packages(&host).len(), 1);
}
