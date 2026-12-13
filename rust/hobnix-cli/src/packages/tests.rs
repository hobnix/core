use super::filter::{Package, accepted_rows, core_first};
use super::index::{facts, valid_name};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn a_manifest_states_its_facts_by_the_lines_the_shell_reads() {
    let found = facts(
        "kind = \"recipe\"\nextension = true\nprotocol = [1]\nwords = [\"edge\", \"ext\", \"Bad\", \"sys\", \"a-b\"]\n# kind = \"capability\"\n",
    );
    assert!(found.recipe() && found.extension() && found.protocol());
    assert!(!found.capability());
    assert_eq!(found.words, ["edge", "a-b"]);
    assert!(facts("kind  =   \"capability\"").capability());
    assert!(!facts("  kind = \"capability\"").capability());
    assert!(!facts("extension = false").extension());
}

#[test]
fn a_package_name_is_lower_case_and_at_most_31_characters() {
    assert!(valid_name("games") && valid_name("a-1") && valid_name(&"a".repeat(31)));
    assert!(
        !valid_name("")
            && !valid_name("Games")
            && !valid_name("1a")
            && !valid_name("-a")
            && !valid_name(&"a".repeat(32))
    );
}

fn rows_of(name: &str, owned: &[&str], commands: &str) -> Vec<String> {
    let owned: BTreeSet<String> = owned.iter().map(|w| (*w).to_string()).collect();
    let taken = BTreeMap::new();
    let package = Package {
        name,
        dir: "/pk/x",
        owned: &owned,
        taken: &taken,
        protocol: true,
    };
    let core = core_first("user\tshare add\ts.sh\t-\n# c\nsys\tsys pool list\tp.sh\t-\n");
    accepted_rows(&package, &core, commands)
}

#[test]
fn a_start_row_needs_its_plan_row_and_a_package_script_gets_its_folder() {
    let rows = rows_of(
        "x",
        &[],
        "sys\tsys ext x start a\ta.sh\t-\th\t-\nsys\tsys ext x start b\tb.sh\t-\th\t-\nsys\tsys ext x plan b\t@/b.sh\t-\th\t-\n",
    );
    assert_eq!(
        rows,
        [
            "sys\tsys ext x start b\tb.sh\t-\th\t-\tproto",
            "sys\tsys ext x plan b\t/pk/x/b.sh\t-\th\t-\tproto"
        ]
    );
}

#[test]
fn an_owned_word_that_the_core_uses_is_refused_and_one_it_does_not_use_is_kept() {
    let rows = rows_of(
        "x",
        &["share", "pool", "mine"],
        "user\tshare steal\ta.sh\t-\th\t-\nsys\tsys pool x\ta.sh\t-\th\t-\nuser\tmine go\ta.sh\t-\th\t-\tchanges\n",
    );
    assert_eq!(rows, ["user\tmine go\ta.sh\t-\th\t-\tchanges,proto"]);
}
