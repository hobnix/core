use super::super::install::tests::code_of;
use super::resolve::{Inputs, Offer, order};
use super::{BundleInput, picked};
use std::collections::{BTreeMap, BTreeSet};

fn offers(lines: &[&str]) -> Inputs {
    Inputs {
        offers: lines
            .iter()
            .filter_map(|line| Offer::from_line(line))
            .collect(),
        added: BTreeSet::from(["mine".to_string()]),
        parts: BTreeMap::new(),
        listed: vec!["kept".to_string()],
    }
}

fn names(list: &str) -> Vec<String> {
    list.split(',').map(str::to_string).collect()
}

#[test]
fn what_is_required_comes_first_and_says_why() {
    let inputs = offers(&[
        "games\tofficial\t1.0.0\t-\tnew\tstreams\tGames",
        "streams\tofficial\t2.0.0\t-\tnew\tkept\tStreams",
        "kept\tofficial\t1.0.0\t1.0.0\tcurrent\t-\tKept",
    ]);
    let done = order(&names("games"), &inputs).expect("order");
    let installed: Vec<&str> = done
        .install
        .iter()
        .map(|fetch| fetch.name.as_str())
        .collect();
    assert_eq!(installed, ["streams", "games"]);
    assert_eq!(done.enable, ["streams", "games"]);
    assert_eq!(done.why, ["also install streams: games requires it"]);
}

#[test]
fn what_has_no_order_is_refused() {
    let inputs = offers(&[
        "a\tofficial\t1\t-\tnew\tb\t-",
        "b\tofficial\t1\t-\tnew\ta\t-",
        "c\tofficial\t1\t-\tnew\tgone\t-",
        "d\tmine\t1\t-\tnew\t-\t-",
        "e\tofficial\t1\t-\tnew\t-\t-",
        "e\tother\t1\t-\tnew\t-\t-",
    ]);
    for (wanted, code) in [
        ("a", "pkg.require-circle"),
        ("c", "pkg.require-missing"),
        ("d", "pkg.added-repo"),
        ("e", "pkg.ambiguous"),
        ("nothing", "pkg.unknown"),
    ] {
        let error = order(&names(wanted), &inputs).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some(code), "{wanted}");
    }
}

#[test]
fn the_list_is_read_once_per_name_and_checked() {
    let input = |names: &str| BundleInput {
        names: names.to_string(),
    };
    assert_eq!(picked(&input("a,b,a")).expect("names"), ["a", "b"]);
    for bad in ["", "a,,b", "A", "a;b", &["a"; 17].join(",")] {
        assert!(picked(&input(bad)).is_err(), "{bad}");
    }
}
