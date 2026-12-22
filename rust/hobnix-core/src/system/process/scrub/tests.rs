use super::*;

const URL: &str = "https://ntfy.example.org/topic-Zq8RvK2mXw?auth=tok3nValue99";

fn secrets() -> Vec<Secret> {
    vec![Secret::new(URL), Secret::new("pa55w0rd-of-the-user")]
}

fn shown(text: &str) -> String {
    reason(text.as_bytes(), &secrets())
}

/// Nothing a secret could be may be in what is shown.
fn assert_clean(text: &str) {
    let out = shown(text);
    for forbidden in [
        "topic-Zq8RvK2mXw",
        "tok3nValue99",
        "pa55w0rd-of-the-user",
        "ntfy.example.org",
    ] {
        assert!(!out.contains(forbidden), "{forbidden} is in {out:?}");
    }
}

#[test]
fn a_plain_message_stays_readable() {
    assert_eq!(
        shown("curl: (6) Could not resolve host\n"),
        "curl: (6) Could not resolve host"
    );
    assert_eq!(shown(""), "-");
}

#[test]
fn the_whole_value_and_its_pieces_are_masked() {
    assert_clean(&format!("could not send to {URL}\n"));
    assert_clean("Could not resolve host: ntfy.example.org\n");
    assert_clean("404 for /topic-Zq8RvK2mXw\n");
    assert_clean("bad auth tok3nValue99\n");
    assert_clean("login failed for pa55w0rd-of-the-user\n");
}

#[test]
fn encoded_shapes_are_masked() {
    assert_clean(&format!("{}\n", percent_encoded(URL)));
    assert_clean(&format!("{}\n", percent_encoded("pa55w0rd-of-the-user")));
    for lead in ["", "x", "xy"] {
        let encoded = base64([lead, "pa55w0rd-of-the-user", "z"].concat().as_bytes());
        assert_clean(&format!("header {encoded}\n"));
        let url_safe = encoded.replace('+', "-").replace('/', "_");
        assert_clean(&format!("header {url_safe}\n"));
    }
    assert_clean(&format!("auth {}\n", base64(URL.as_bytes())));
}

#[test]
fn a_value_split_over_lines_leaves_nothing() {
    assert_eq!(shown("pa55w0rd-of\n-the-user\n"), "-");
    assert_eq!(shown("topic-Zq8\nRvK2mXw\n"), "-");
}

#[test]
fn only_the_first_line_is_kept_and_it_is_cut() {
    assert_eq!(shown("first\nsecond\n"), "first");
    assert_eq!(shown(&"x ".repeat(80)).chars().count(), 100);
    assert_eq!(
        shown("see https://other.example/x now"),
        "see <address> now"
    );
    assert_eq!(
        shown("token abcdefghijklmnopqrstuvwxyz0123 end"),
        "token ... end"
    );
}

#[test]
fn short_values_are_not_masked() {
    let out = reason(b"port 25 is closed", &[Secret::new("25")]);
    assert_eq!(out, "port 25 is closed");
}
