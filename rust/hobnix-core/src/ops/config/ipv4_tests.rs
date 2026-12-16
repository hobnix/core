//! The networks against what Python's `ipaddress` did with the same texts (`ipv4.json`, made by running it).

use super::ipv4::{Network, NotANetwork};
use serde_json::Value;

#[test]
fn every_text_is_read_as_python_reads_it() {
    let golden: Value = serde_json::from_str(include_str!("ipv4.json")).expect("golden");
    let cases = golden["networks"].as_array().expect("cases");
    assert!(cases.len() >= 40);
    for case in cases {
        let text = case["text"].as_str().expect("text");
        for (name, is_strict) in [("strict", true), ("loose", false)] {
            let expected = &case[name];
            let found = Network::parse(text, is_strict);
            match (expected.as_str(), found) {
                (Some("bad"), Err(NotANetwork::Spelling))
                | (Some("host"), Err(NotANetwork::HostBits)) => {}
                (None, Ok(network)) => {
                    let pair = (
                        expected[0].as_u64().expect("n"),
                        expected[1].as_u64().expect("p"),
                    );
                    let (first, prefix) = network.as_pair();
                    assert_eq!(
                        (u64::from(first), u64::from(prefix)),
                        pair,
                        "{text:?} {name}"
                    );
                }
                other => panic!("{text:?} {name}: Python says {expected}, here {other:?}"),
            }
        }
    }
}

#[test]
fn a_network_inside_another_is_told_as_python_tells_it() {
    let golden: Value = serde_json::from_str(include_str!("ipv4.json")).expect("golden");
    for case in golden["subnets"].as_array().expect("pairs") {
        let inner = Network::parse(case["a"].as_str().expect("a"), false).expect("a");
        let outer = Network::parse(case["b"].as_str().expect("b"), true).expect("b");
        assert_eq!(
            inner.is_inside(outer),
            case["inside"].as_bool().expect("bool"),
            "{case}"
        );
    }
}
