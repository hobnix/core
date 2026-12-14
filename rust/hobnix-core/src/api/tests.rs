use super::*;
use serde_json::json;

/// A file of the repository, read from beside the source (pkgs/hobnix.nix puts it there in the check phase).
fn repository_file(path: &str) -> String {
    let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).expect(path)
}

#[test]
fn the_level_is_the_one_of_scripts_lib_api_level() {
    let text = repository_file("scripts/lib/api-level");
    assert_eq!(text.trim().parse::<u32>().unwrap(), API_LEVEL);
}

#[test]
fn the_codes_are_in_the_catalogue_of_the_run_layer() {
    let catalogue = repository_file("scripts/lib/error-codes.tsv");
    for code in [UNKNOWN_FIELD, REQUEST_ID_MISSING, REQUEST_ID_REUSED] {
        let row = catalogue
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .find(|columns| columns.first() == Some(&code));
        assert_eq!(
            row.and_then(|columns| columns.get(1).copied()),
            Some("run"),
            "{code}"
        );
    }
}

#[test]
fn the_tier_is_written_in_lower_case() {
    assert_eq!(serde_json::to_string(&Tier::Public).unwrap(), "\"public\"");
    assert_eq!(
        serde_json::to_string(&Tier::Internal).unwrap(),
        "\"internal\""
    );
    assert_eq!(
        serde_json::from_str::<Tier>("\"internal\"").unwrap(),
        Tier::Internal
    );
    assert!(serde_json::from_str::<Tier>("\"Public\"").is_err());
}

#[test]
fn an_error_body_has_code_and_error_and_ignores_more() {
    let body = ErrorBody::new(
        UNKNOWN_FIELD,
        "The request has a field this server does not know.",
    );
    assert_eq!(
        serde_json::to_value(&body).unwrap(),
        json!({"code": "api.unknown-field", "error": "The request has a field this server does not know."})
    );
    let read: ErrorBody = serde_json::from_value(
        json!({"code": "x.y", "error": "e", "details": {"field": "z"}, "rc": 1}),
    )
    .unwrap();
    assert_eq!(read.code, "x.y");
    assert_eq!(read.details.unwrap().get("field"), Some(&json!("z")));
    assert!(serde_json::from_value::<ErrorBody>(json!({"error": "no code"})).is_err());
}

#[test]
fn idempotency_keys_are_16_to_64_plain_characters() {
    for good in [
        "a".repeat(16),
        "Z9_-".repeat(16),
        "click-0123456789ab".to_string(),
    ] {
        let key = IdempotencyKey::parse(&good).unwrap();
        assert_eq!(key.as_str(), good);
        assert_eq!(key.into_request_id().as_str(), good);
    }
    let long = "x".repeat(1024 * 1024);
    let space = format!("{} b", "a".repeat(16));
    let dots = format!("{}..", "a".repeat(16));
    for bad in [
        "a".repeat(15),
        "a".repeat(65),
        space,
        dots,
        String::new(),
        format!("{}é", "a".repeat(16)),
        long,
    ] {
        let error = IdempotencyKey::parse(&bad).unwrap_err();
        assert!(matches!(error, crate::Error::Refused(_)), "{bad}");
        assert_eq!(error.to_string(), "bad idempotency key");
    }
}

fn sample_event() -> DomainEvent {
    DomainEvent {
        id: 42,
        time: 1_764_800_000,
        source: "job".to_string(),
        kind: "job.failed".to_string(),
        subject: "20261204-120000-backup-abcd".to_string(),
        level: "error".to_string(),
        text: "backup failed".to_string(),
        payload: Some(json!({"unit": "hs-job-backup"})),
        version: 1,
    }
}

#[test]
fn each_frame_goes_through_its_data_and_back() {
    for frame in [
        Frame::Domain(Box::new(sample_event())),
        Frame::Resync,
        Frame::Beat,
    ] {
        let data = frame.data().unwrap();
        assert_eq!(
            Frame::parse(frame.name(), &data).unwrap(),
            Some(frame.clone())
        );
    }
    assert_eq!(Frame::Resync.data().unwrap(), "{}");
    assert_eq!(Frame::Beat.id(), None);
    assert_eq!(Frame::Domain(Box::new(sample_event())).id(), Some(42));
}

#[test]
fn a_domain_frame_has_the_fields_of_rule_10() {
    let data = Frame::Domain(Box::new(sample_event())).data().unwrap();
    let value: serde_json::Value = serde_json::from_str(&data).unwrap();
    let mut keys: Vec<&String> = value.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "id", "kind", "level", "payload", "source", "subject", "text", "time", "v"
        ]
    );
}

#[test]
fn a_row_of_today_without_v_is_version_1() {
    // scripts/web-serve.py sends the row without `v`, payload null when it is not an object
    let row = r#"{"id": 7, "time": 1, "source": "storage", "kind": "pool.degraded", "subject": "", "level": "warn", "text": "", "payload": null}"#;
    let Some(Frame::Domain(event)) = Frame::parse("domain", row).unwrap() else {
        panic!("a domain frame");
    };
    assert_eq!((event.id, event.version, event.payload), (7, 1, None));
}

#[test]
fn internal_and_unknown_frames_are_not_public() {
    for name in ["changed", "down", "up", "end", ""] {
        assert_eq!(Frame::parse(name, "{}").unwrap(), None, "{name}");
    }
    assert!(Frame::parse("beat", "[]").is_err());
    assert!(Frame::parse("domain", "{}").is_err());
}
