mod signin;

use super::codec::{LineError, read_line, read_line_within, write_line};
use super::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::io::Cursor;

/// `value` written as a line and read back.
fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) {
    let line = write_line(value).unwrap();
    assert_eq!(line.last(), Some(&b'\n'));
    let read = read_line(&mut Cursor::new(line)).unwrap().unwrap();
    assert_eq!(&serde_json::from_slice::<T>(&read).unwrap(), value);
}

fn page_values() -> PageValues {
    PageValues {
        accent: "#4f46e5".to_owned(),
        terminal: true,
        locked: false,
        domain: Some(Domain {
            available: true,
            workgroup: "HOME".to_owned(),
            realm: "ad.home.lan".to_owned(),
        }),
        local_user: "adminuser".to_owned(),
        setup_open: false,
    }
}

#[test]
fn every_type_survives_a_round_trip() {
    round_trip(&Hello::new());
    for request in [Request::Page, Request::Facts] {
        let line = write_line(&request).unwrap();
        let read: Request = serde_json::from_slice(&line).unwrap();
        assert_eq!(read.operation(), request.operation());
    }
    round_trip(&Reply::Ok {
        value: json!({"a": [1, 2]}),
    });
    round_trip(&Hello { protocol: 7 }.check().unwrap_err());
    round_trip(&page_values());
    round_trip(&PageValues {
        domain: None,
        ..page_values()
    });
    round_trip(&Fact {
        dot: "ok".to_owned(),
        text: "Last backup 3 hours ago".to_owned(),
    });
}

#[test]
fn the_lines_look_as_documented() {
    assert_eq!(write_line(&Hello::new()).unwrap(), b"{\"protocol\":1}\n");
    assert_eq!(
        write_line(&Request::Facts).unwrap(),
        b"{\"op\":\"facts\"}\n"
    );
    let reply = serde_json::to_value(Reply::Ok { value: json!([]) }).unwrap();
    assert_eq!(reply, json!({"status": "ok", "value": []}));
    let page = serde_json::to_value(page_values()).unwrap();
    assert_eq!(
        page["domain"],
        json!({"available": true, "workgroup": "HOME", "realm": "ad.home.lan"})
    );
    assert_eq!(page["local_user"], "adminuser");
}

#[test]
fn an_unknown_operation_is_refused() {
    for line in [
        r#"{"op":"run"}"#,
        r#"{"op":"Page"}"#,
        r#"{"op":"hs sys status"}"#,
        r"{}",
    ] {
        assert!(serde_json::from_str::<Request>(line).is_err(), "{line}");
    }
    assert!(matches!(
        serde_json::from_str::<Request>(r#"{"op":"page"}"#).unwrap(),
        Request::Page
    ));
}

#[test]
fn a_session_operation_is_read_with_its_fields() {
    let line = r#"{"op":"login","realm":"local","user":"adminuser","password":"pw","client":"192.168.1.5","ua":"Firefox"}"#;
    let request = serde_json::from_str::<Request>(line).unwrap();
    assert_eq!(request.operation(), "login");
    assert!(!format!("{request:?}").contains("\"pw\""));
    let written = String::from_utf8(write_line(&request).unwrap()).unwrap();
    assert!(written.contains(r#""op":"login""#));
    assert_eq!(written.matches(r#""op""#).count(), 1);
}

#[test]
fn a_session_operation_refuses_unknown_and_repeated_fields() {
    for line in [
        r#"{"op":"session","cookie":"abc","extra":1}"#,
        r#"{"op":"session","cookie":"abc","cookie":"def"}"#,
        r#"{"op":"session"}"#,
    ] {
        assert!(serde_json::from_str::<Request>(line).is_err(), "{line}");
    }
}

#[test]
fn a_long_password_is_refused_at_login_but_reaches_the_setup() {
    let long = "x".repeat(300);
    let login = format!(
        r#"{{"op":"login","realm":"local","user":"a","password":"{long}","client":"c","ua":"u"}}"#
    );
    let error = serde_json::from_str::<Request>(&login)
        .unwrap_err()
        .to_string();
    assert!(!error.contains(&long));
    // the setup checks the throttle before the password (web-serve.py `_setup`), so the daemon gets the long one
    let setup =
        format!(r#"{{"op":"setup","token":"ABC","password":"{long}","client":"c","ua":"u"}}"#);
    assert_eq!(
        serde_json::from_str::<Request>(&setup).unwrap().operation(),
        "setup"
    );
}

#[test]
fn an_unknown_field_is_refused() {
    for line in [
        r#"{"op":"page","args":["x"]}"#,
        r#"{"op":"facts","locked":true}"#,
    ] {
        assert!(serde_json::from_str::<Request>(line).is_err(), "{line}");
    }
    assert!(serde_json::from_str::<Reply>(r#"{"status":"ok","value":1,"more":2}"#).is_err());
    let mut page = serde_json::to_value(page_values()).unwrap();
    page["facts"] = json!([]);
    assert!(serde_json::from_value::<PageValues>(page).is_err());
}

#[test]
fn a_malformed_request_is_refused() {
    let lines: [&[u8]; 8] = [
        b"[]",
        b"null",
        br#"{"op":1}"#,
        b"{\"op\":\"pa\xffge\"}",
        b"\xff\xfe",
        br#"{"op":"page","op":"facts"}"#,
        br#"{"op":"facts","op":"facts"}"#,
        br#"{"op":"page","extra":null}"#,
    ];
    for line in lines {
        assert!(
            serde_json::from_slice::<Request>(line).is_err(),
            "{}",
            String::from_utf8_lossy(line)
        );
    }
    let duplicate = serde_json::from_str::<Request>(r#"{"op":"page","op":"facts"}"#).unwrap_err();
    assert!(
        duplicate.to_string().contains("duplicate field"),
        "{duplicate}"
    );
}

#[test]
fn another_protocol_number_gives_daemon_protocol() {
    assert_eq!(Hello::new().check(), Ok(()));
    let hello: Hello = serde_json::from_str(r#"{"protocol":2,"new":true}"#).unwrap();
    match hello.check() {
        Err(Reply::Error { code, .. }) => assert_eq!(code, DAEMON_PROTOCOL),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_line_longer_than_max_line_is_refused() {
    let mut long = vec![b'x'; MAX_LINE + 1];
    long.push(b'\n');
    assert!(matches!(
        read_line(&mut Cursor::new(long)),
        Err(LineError::TooLong)
    ));
    let mut fits = vec![b'x'; MAX_LINE];
    fits.push(b'\n');
    fits.extend_from_slice(b"next");
    let mut input = Cursor::new(fits);
    assert_eq!(
        read_line(&mut input).unwrap().map(|line| line.len()),
        Some(MAX_LINE)
    );
    assert_eq!(read_line(&mut input).unwrap(), Some(b"next".to_vec()));
    assert_eq!(read_line(&mut input).unwrap(), None);
}

#[test]
fn a_long_line_is_not_read_whole() {
    let mut input = Cursor::new(vec![b'x'; 3 * MAX_LINE]);
    assert!(matches!(read_line(&mut input), Err(LineError::TooLong)));
    assert_eq!(input.position(), u64::try_from(MAX_LINE + 1).unwrap());
}

#[test]
fn a_reader_with_its_own_limit_reads_up_to_it() {
    let mut long = vec![b'x'; MAX_LINE + 1];
    long.push(b'\n');
    assert_eq!(
        read_line_within(&mut Cursor::new(long.clone()), MAX_REQUEST_LINE)
            .unwrap()
            .map(|line| line.len()),
        Some(MAX_LINE + 1)
    );
    assert!(matches!(
        read_line_within(&mut Cursor::new(long), MAX_LINE),
        Err(LineError::TooLong)
    ));
    let mut over = vec![b'x'; MAX_REQUEST_LINE + 1];
    over.push(b'\n');
    assert!(matches!(
        read_line_within(&mut Cursor::new(over), MAX_REQUEST_LINE),
        Err(LineError::TooLong)
    ));
}

#[test]
fn the_codes_are_in_the_catalogue_of_the_run_layer() {
    let path = format!(
        "{}/../../scripts/lib/error-codes.tsv",
        env!("CARGO_MANIFEST_DIR")
    );
    let catalogue = std::fs::read_to_string(&path).expect(&path);
    for code in [DAEMON_AWAY, DAEMON_PROTOCOL, DAEMON_LINE_TOO_LONG] {
        let layer = catalogue
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .find(|columns| columns.first() == Some(&code))
            .and_then(|columns| columns.get(1).copied());
        assert_eq!(layer, Some("run"), "{code}");
    }
}
