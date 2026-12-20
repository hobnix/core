use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_string()).collect()
}

#[test]
fn the_words_are_checked_in_the_order_of_the_script() {
    let unknown = parse(&words(&["plan", "wipe", "x"])).expect_err("action");
    assert_eq!(unknown.code, "action.unknown");
    let missing = parse(&words(&["plan", "add"])).expect_err("key");
    assert_eq!(missing.code, "ssh.key-missing");
    let option = parse(&words(&["plan", "add", "k", "--evil"])).expect_err("option");
    assert_eq!(option.code, "option.unknown");
}

#[test]
fn a_request_has_its_verb_action_argument_and_confirmation() {
    let args = words(&["start", "remove", "SHA256:x", "--confirm", "remove"]);
    let request = parse(&args).expect("request");
    assert_eq!(
        request,
        Request {
            is_start: true,
            is_remove: true,
            argument: "SHA256:x",
            confirm: "remove"
        }
    );
    let plain_args = words(&["plan", "add", "key"]);
    let plain = parse(&plain_args).expect("request");
    assert!(!plain.is_start && !plain.is_remove && plain.confirm.is_empty());
}

#[test]
fn a_refusal_has_the_lines_of_refuse_code() {
    assert_eq!(
        refusal_lines("that is too long", Some("ssh.too-long")),
        "status\trefused\nreason\tthat is too long\ncode\tssh.too-long\n"
    );
}

#[test]
fn a_key_refusal_is_answered_with_its_code() {
    assert_eq!(
        refused_lines(&KeyRefusal::LastKey.refused()),
        format!(
            "status\trefused\nreason\t{}\ncode\tssh.last-key\n",
            KeyRefusal::LastKey.reason()
        )
    );
}
