use super::*;

fn why(body: &str) -> Option<&'static str> {
    problem(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>"
    ))
    .unwrap()
}

#[test]
fn a_plain_icon_with_references_into_itself_passes() {
    assert_eq!(
        why(r##"<path fill="url(#g)"/><a href="#x"/><g data-on="1"/>"##),
        None
    );
}

#[test]
fn script_handlers_and_animation_are_refused() {
    for body in [
        "<SCRIPT/>",
        "<g onload=x>",
        "<g\u{a0}onload\u{1c}= x>",
        "<set attributeName=a>",
        "<a href=javascript:x>",
        "<foreignObject/>",
        "<!ENTITY a>",
    ] {
        assert!(why(body).is_some(), "{body}");
    }
}

#[test]
fn every_reference_out_of_the_file_is_refused() {
    for body in [
        r#"<image href="a.png"/>"#,
        r#"<path fill="url( #g)"/>"#,
        r#"<path fill="url('#g')"/>"#,
        "<style>@import 'a';</style>",
        "http://example.org/",
        "https://www.w3.org.example.org",
    ] {
        assert_eq!(why(body), Some("has an external reference"), "{body}");
    }
}
