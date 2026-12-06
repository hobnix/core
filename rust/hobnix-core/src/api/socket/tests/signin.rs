//! The sign-in lines: secrets stay out of `Debug` and error texts, unknown and repeated fields are refused.

use super::super::*;
use crate::auth::Role;
use serde_json::json;

const SECRET: &str = "s3cret-Pa55word";

fn request() -> AuthRequest {
    AuthRequest {
        credential: Credential::Cookie {
            token: Presented::new("tok-abc").unwrap(),
            csrf: Presented::new("csrf-xyz"),
        },
        client: "192.168.1.20".to_owned(),
        words: vec!["ct".to_owned(), "restart".to_owned()],
        change: true,
    }
}

#[test]
fn a_password_is_a_json_string_and_never_shown() {
    let pw: Password = serde_json::from_str(&json!(SECRET).to_string()).unwrap();
    assert_eq!(pw.expose(), SECRET);
    assert_eq!(format!("{pw:?}"), "***");
    assert_eq!(serde_json::to_value(&pw).unwrap(), json!(SECRET));
    assert_eq!(pw.setup_problem(), None);
    assert_eq!(pw.into_secret().expose(), SECRET);
    let short = Password::new("short").unwrap();
    assert_eq!(
        short.setup_problem(),
        Some("The password needs at least 10 characters.")
    );
    let two_lines = Password::new("one\nline two").unwrap();
    assert!(two_lines.setup_problem().is_some());
}

#[test]
fn a_password_over_256_characters_is_refused_without_quoting_it() {
    assert!(Password::new("ä".repeat(256)).is_some());
    assert!(Password::new("x".repeat(257)).is_none());
    let long = "y".repeat(257);
    let err = serde_json::from_str::<Password>(&json!(long).to_string()).unwrap_err();
    assert!(!err.to_string().contains("yyy"), "{err}");
    assert!(serde_json::from_str::<Password>("12").is_err());
    assert!(serde_json::from_str::<Presented>(&json!("z".repeat(4097)).to_string()).is_err());
}

#[test]
fn an_auth_request_survives_a_round_trip_and_hides_its_secrets() {
    let line = serde_json::to_value(request()).unwrap();
    assert_eq!(
        line["credential"],
        json!({"kind": "cookie", "token": "tok-abc", "csrf": "csrf-xyz"})
    );
    let back: AuthRequest = serde_json::from_value(line).unwrap();
    let shown = format!("{back:?}");
    assert!(
        !shown.contains("tok-abc") && !shown.contains("csrf-xyz"),
        "{shown}"
    );
    let bearer: Credential =
        serde_json::from_value(json!({"kind": "bearer", "header": "Bearer hn_x"})).unwrap();
    assert!(!format!("{bearer:?}").contains("hn_x"));
    let no_csrf: Credential =
        serde_json::from_value(json!({"kind": "cookie", "token": "t"})).unwrap();
    assert!(matches!(no_csrf, Credential::Cookie { csrf: None, .. }));
}

#[test]
fn unknown_and_repeated_fields_are_refused() {
    let lines = [
        r#"{"kind":"cookie","token":"a","extra":1}"#,
        r#"{"kind":"cookie","token":"a","token":"b"}"#,
        r#"{"kind":"bearer","kind":"cookie","header":"a"}"#,
        r#"{"kind":"basic","header":"a"}"#,
        r#"{"kind":"bearer"}"#,
    ];
    for line in lines {
        assert!(serde_json::from_str::<Credential>(line).is_err(), "{line}");
    }
    let mut extra = serde_json::to_value(request()).unwrap();
    extra["user"] = json!("admin");
    assert!(serde_json::from_value::<AuthRequest>(extra).is_err());
    let twice = r#"{"credential":{"kind":"bearer","header":"h"},"client":"a","client":"b","words":[],"change":false}"#;
    assert!(serde_json::from_str::<AuthRequest>(twice).is_err());
    for line in [
        r#"{"outcome":"allowed","user":"u","realm":"local","role":"admin","actor":"u","more":1}"#,
        r#"{"outcome":"refused","status":401,"error":"e","status":403}"#,
        r#"{"outcome":"allowed","user":"u","realm":"local","role":"root","actor":"u"}"#,
    ] {
        assert!(serde_json::from_str::<AuthOutcome>(line).is_err(), "{line}");
    }
}

#[test]
fn auth_outcomes_round_trip() {
    for outcome in [
        AuthOutcome::Allowed {
            user: "HOME\\anna".to_owned(),
            realm: "domain".to_owned(),
            role: Role::AppManager,
            actor: "HOME_anna".to_owned(),
        },
        AuthOutcome::Refused {
            status: 429,
            error: "Too many tries. Wait 30 seconds.".to_owned(),
            retry_after: Some(30),
            bearer: false,
            required: None,
            role: None,
        },
        AuthOutcome::Refused {
            status: 403,
            error: "Your role (viewer) may not do this. It needs admin.".to_owned(),
            retry_after: None,
            bearer: false,
            required: Some(Role::Admin),
            role: Some(Role::Viewer),
        },
    ] {
        let line = serde_json::to_string(&outcome).unwrap();
        assert_eq!(serde_json::from_str::<AuthOutcome>(&line).unwrap(), outcome);
    }
    let short: AuthOutcome =
        serde_json::from_str(r#"{"outcome":"refused","status":401,"error":"Sign in first."}"#)
            .unwrap();
    assert!(matches!(
        short,
        AuthOutcome::Refused {
            retry_after: None,
            bearer: false,
            required: None,
            ..
        }
    ));
}

#[test]
fn an_auth_request_is_the_operation_auth() {
    let line = serde_json::to_value(Request::Auth(request())).unwrap();
    assert_eq!(line["op"], json!("auth"));
    assert_eq!(line["words"], json!(["ct", "restart"]));
    let back: Request = serde_json::from_value(line.clone()).unwrap();
    assert_eq!(back.operation(), "auth");
    assert!(matches!(
        back,
        Request::Auth(AuthRequest { change: true, .. })
    ));
    let mut extra = line;
    extra["role"] = json!("admin");
    let err = serde_json::from_value::<Request>(extra).unwrap_err();
    assert!(!err.to_string().contains("tok-abc"), "{err}");
}
