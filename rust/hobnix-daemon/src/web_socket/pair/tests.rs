use super::*;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use serde_json::json;

fn door(answers: Vec<(&'static str, i32, &'static str)>) -> Pair {
    Pair::new(Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts {
            sys_changes: answers,
            ..FakeScripts::default()
        }),
    ))
}

fn ask(client: &str, accept: bool, body: Option<&str>) -> PairRequest {
    PairRequest {
        client: client.to_owned(),
        accept,
        body: body.map(str::to_owned),
    }
}

fn said(code: u16, error: &str) -> ChangeOutcome {
    ChangeOutcome::Answer {
        code,
        body: json!({"v": 1, "error": error}),
    }
}

#[test]
fn the_door_is_for_the_home_network_and_the_tailnet() {
    for yes in [
        "127.0.0.1",
        "::1",
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.5",
        "169.254.1.1",
        "fe80::1",
        "fe80::1%eth0",
        "fc00::1",
        "fd12:3456::1",
        "100.64.0.1",
        "100.127.255.255",
        "fd7a:115c:a1e0::1",
        "::ffff:192.168.1.5",
        "::ffff:100.100.1.1",
    ] {
        assert!(is_home_network(yes), "{yes}");
    }
    for no in [
        "8.8.8.8",
        "172.15.0.1",
        "172.32.0.1",
        "100.63.255.255",
        "100.128.0.1",
        "192.169.1.1",
        "11.0.0.1",
        "2001:db8::1",
        "2001::1",
        "64:ff9b:1::1",
        "fec0::1",
        "::ffff:8.8.8.8",
        "-",
        "",
        "not an address",
        "192.168.1",
        "::ffff:",
    ] {
        assert!(!is_home_network(no), "{no}");
    }
}

#[test]
fn a_claim_and_a_push_run_their_own_word_with_the_source() {
    let both = door(vec![
        (
            "remote claim --source 192.168.1.5",
            0,
            "{\"v\":1,\"sealed\":\"abc\"}\n",
        ),
        (
            "remote accept --source 192.168.1.5",
            0,
            "{\"v\":1,\"ok\":true}\n",
        ),
    ]);
    assert_eq!(
        both.answer(&ask("192.168.1.5", false, Some("{}"))),
        ChangeOutcome::Answer {
            code: 200,
            body: json!({"v": 1, "sealed": "abc"})
        }
    );
    assert_eq!(
        both.answer(&ask("192.168.1.5", true, Some("{}"))),
        ChangeOutcome::Answer {
            code: 200,
            body: json!({"v": 1, "ok": true})
        }
    );
}

#[test]
fn what_the_script_refuses_is_one_of_three_shapes() {
    let words = "remote claim --source 100.100.1.1";
    let refused = |code: i32, output: &'static str| {
        door(vec![(words, code, output)]).answer(&ask("100.100.1.1", false, Some("{}")))
    };
    assert_eq!(
        refused(1, "{\"v\":1,\"error\":\"code.unknown\"}"),
        said(404, "code.unknown")
    );
    assert_eq!(
        refused(1, "{\"v\":1,\"error\":\"code.rate\"}"),
        said(429, "code.rate")
    );
    assert_eq!(
        refused(1, "{\"v\":1,\"error\":\"code.unavailable\"}"),
        said(503, "code.unavailable")
    );
    assert_eq!(
        refused(3, "{\"error\":\"something else\"}"),
        said(503, "code.unavailable")
    );
    assert_eq!(refused(1, "[1]"), said(503, "code.unavailable"));
    assert_eq!(refused(1, "not json"), said(503, "code.unavailable"));
    assert_eq!(
        refused(127, ""),
        said(503, "code.unavailable"),
        "a script that could not run"
    );
    assert_eq!(
        refused(0, "not json"),
        said(503, "code.unavailable"),
        "a success that is no JSON"
    );
}

#[test]
fn a_foreign_address_and_a_body_that_is_not_there_are_the_same_404_and_run_nothing() {
    // the stand-in would say yes to everything: the answer must not come from it
    let yes = door(vec![
        ("remote claim --source 8.8.8.8", 0, "{\"v\":1,\"ok\":true}"),
        (
            "remote claim --source 192.168.1.5",
            0,
            "{\"v\":1,\"ok\":true}",
        ),
    ]);
    assert_eq!(
        yes.answer(&ask("8.8.8.8", false, Some("{}"))),
        said(404, "code.unknown")
    );
    assert_eq!(
        yes.answer(&ask("-", false, Some("{}"))),
        said(404, "code.unknown")
    );
    assert_eq!(
        yes.answer(&ask("192.168.1.5", false, None)),
        said(404, "code.unknown")
    );
}
