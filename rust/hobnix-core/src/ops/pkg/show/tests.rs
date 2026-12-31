use super::steps::steps;
use super::*;

fn manifest(text: &str) -> Table {
    text.parse().unwrap()
}

#[test]
fn a_value_is_one_field() {
    let table = manifest("a = \" x\\n\\ty \"\nb = [1, true, \"c\"]\nc = []\nd = 1.5\n");
    assert_eq!(field(table.get("a")).unwrap(), "x y");
    assert_eq!(field(table.get("b")).unwrap(), "1,True,c");
    assert_eq!(field(table.get("c")).unwrap(), "-");
    assert_eq!(field(None).unwrap(), "-");
    assert!(field(table.get("d")).is_err());
}

#[test]
fn a_package_adds_no_line_of_its_own() {
    let rows = steps(&manifest(
        "kind = \"recipe\"\nneeds = [\"a\\nstatus\\tok\"]\n",
    ))
    .unwrap();
    let lines: String = rows.iter().map(|row| clean_row(row)).collect();
    assert_eq!(lines.lines().count(), rows.len());
}

#[test]
fn the_steps_follow_the_kind() {
    let names = |text: &str| -> Vec<String> {
        steps(&manifest(text))
            .unwrap()
            .into_iter()
            .filter_map(|row| row.get(1).cloned())
            .collect()
    };
    assert_eq!(
        names("kind = \"capability\"\nmodule = \"m.nix\"\n"),
        ["read", "on", "rebuild", "check"]
    );
    assert_eq!(
        names("kind = \"recipe\"\nask = [{key = \"a\"}]\n[app.health]\nurl = \"/\"\n"),
        ["read", "ask", "run", "check", "done"]
    );
}
