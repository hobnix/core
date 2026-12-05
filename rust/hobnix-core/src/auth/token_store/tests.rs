use super::*;
use std::os::unix::fs::MetadataExt;

/// Each fill gives the next byte value everywhere: every token is new.
struct Bytes(u8);
impl Random for Bytes {
    fn fill(&mut self, buf: &mut [u8]) -> Result<()> {
        self.0 = self.0.wrapping_add(1);
        buf.fill(self.0);
        Ok(())
    }
}

/// A random source that is not there.
struct NoSource;
impl Random for NoSource {
    fn fill(&mut self, _buf: &mut [u8]) -> Result<()> {
        Err(Error::failed("no random source"))
    }
}

fn store(name: &str) -> TokenStore {
    let folder = std::env::temp_dir().join(format!("hobnix-tokens-{}-{name}", std::process::id()));
    if folder.exists() {
        fs::remove_dir_all(&folder).expect("a fresh folder");
    }
    TokenStore::new(folder.join("api-tokens.json"))
}

fn ask<'a>(name: &'a str, role: &'a str) -> NewToken<'a> {
    NewToken {
        name,
        owner: "anna",
        realm: "domain",
        role,
        days: 90,
        cap: None,
    }
}

fn refusal(result: Result<Created>) -> String {
    match result {
        Err(Error::Refused(reason)) => reason.message().to_owned(),
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn only_the_hash_is_kept_in_a_private_file_with_empty_scopes() {
    let st = store("hash");
    let made = st
        .create(&ask("dash", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    let text = fs::read_to_string(st.path()).expect("the file");
    let token = made.token.expose();
    assert!(is_token(token));
    let secret_part = token.get(3..).expect("a long token");
    assert!(!text.contains(token) && !text.contains(secret_part));
    assert!(text.contains(&token_hash(token)));
    assert!(text.contains("\"scopes\":[]"));
    assert_eq!(fs::metadata(st.path()).expect("meta").mode() & 0o777, 0o600);
    assert_eq!(Some(made.record.id.as_str()), token.get(3..11));
    assert_eq!(made.record.expires - made.record.created, 90 * 86_400);
    assert_eq!(st.find(token).map(|row| row.name), Some("dash".to_owned()));
    assert!(!st.temporary_path().exists());
}

#[test]
fn refusals_have_the_sentences_of_python_and_write_nothing() {
    let st = store("refusals");
    st.create(&ask("dash", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    let before = fs::read(st.path()).expect("the file");
    let taken = refusal(st.create(&ask("dash", "viewer"), 1000, &mut Bytes(9)));
    assert_eq!(taken, "There is a token with this name already.");
    let role = refusal(st.create(&ask("x", "root"), 1000, &mut Bytes(9)));
    assert_eq!(role, "The role is viewer, app-manager or admin.");
    let capped = NewToken {
        cap: Some("app-manager"),
        ..ask("x", "admin")
    };
    assert_eq!(
        refusal(st.create(&capped, 1000, &mut Bytes(9))),
        "A token cannot have more than your own role (app-manager)."
    );
    for days in [0, 366, i64::MAX] {
        let long = NewToken {
            days,
            ..ask("x", "viewer")
        };
        assert!(
            refusal(st.create(&long, 1000, &mut Bytes(9)))
                .starts_with("A token lives 1 to 365 days")
        );
    }
    assert_eq!(fs::read(st.path()).expect("the file"), before);
    assert!(st.check(&ask("y", "viewer")).is_ok());
    assert!(st.check(&ask("dash", "viewer")).is_err());
}

#[test]
fn no_random_source_no_token() {
    let st = store("random");
    assert!(matches!(
        st.create(&ask("dash", "viewer"), 1000, &mut NoSource),
        Err(Error::Failed(_))
    ));
    assert!(st.rows().is_empty());
}

#[test]
fn revoke_by_name_and_owner() {
    let st = store("revoke");
    st.create(&ask("dash", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    assert!(!st.revoke("dash", Some("mia")).expect("revoke"));
    assert!(st.revoke("dash", Some("anna")).expect("revoke"));
    assert!(!st.revoke("dash", None).expect("revoke"));
    assert!(st.rows().is_empty());
}

#[test]
fn an_older_row_loads_and_gets_empty_scopes_on_the_next_write() {
    let st = store("older");
    fs::create_dir_all(st.path().parent().expect("a folder")).expect("folder");
    let old = format!(
        "{{\"tokens\": [{{\"id\": \"AAECAwQF\", \"name\": \"ci\", \"owner\": \"HOME_mia\", \"realm\": \"domain\", \"role\": \"app-manager\", \
         \"hash\": \"{}\", \"created\": 1700000000, \"expires\": 1702592000, \"later\": 1}}, \"not a row\", {{\"hash\": \"short\"}}]}}",
        "8f".repeat(32)
    );
    fs::write(st.path(), old).expect("write");
    assert_eq!(st.rows().len(), 1);
    st.create(&ask("dash", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    let file: Value =
        serde_json::from_str(&fs::read_to_string(st.path()).expect("the file")).expect("json");
    let rows = file["tokens"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row["scopes"] == serde_json::json!([]))
    );
    assert_eq!(rows[0]["name"], "ci");
}

fn file_rows(st: &TokenStore) -> Vec<Value> {
    let file: Value =
        serde_json::from_str(&fs::read_to_string(st.path()).expect("the file")).expect("json");
    file["tokens"].as_array().expect("rows").clone()
}

#[test]
fn an_unknown_field_survives_create_and_revoke() {
    let st = store("unknown");
    st.create(&ask("ci", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    let mut rows = file_rows(&st);
    rows[0]["note"] = serde_json::json!({"from": "a newer writer"});
    fs::write(st.path(), serde_json::json!({ "tokens": rows }).to_string()).expect("write");
    st.create(&ask("dash", "viewer"), 1000, &mut Bytes(5))
        .expect("made");
    assert_eq!(file_rows(&st)[0]["note"]["from"], "a newer writer");
    st.create(&ask("gone", "viewer"), 1000, &mut Bytes(9))
        .expect("made");
    assert!(st.revoke("gone", None).expect("revoke"));
    let left = file_rows(&st);
    assert_eq!(left.len(), 2);
    assert_eq!(left[0]["note"]["from"], "a newer writer");
}

#[test]
fn a_row_that_is_no_record_is_kept_as_it_was() {
    let st = store("odd");
    fs::create_dir_all(st.path().parent().expect("a folder")).expect("folder");
    let odd = serde_json::json!({"id": "AAECAwQF", "name": "odd", "owner": "mia", "role": "viewer",
        "hash": "8f".repeat(32), "created": 1_700_000_000.5, "expires": 1_702_592_000});
    fs::write(
        st.path(),
        serde_json::json!({ "tokens": [odd] }).to_string(),
    )
    .expect("write");
    assert!(st.rows().is_empty());
    let taken = refusal(st.create(&ask("odd", "viewer"), 1000, &mut Bytes(0)));
    assert_eq!(taken, "There is a token with this name already.");
    st.create(&ask("dash", "viewer"), 1000, &mut Bytes(0))
        .expect("made");
    assert!(st.revoke("dash", None).expect("revoke"));
    assert_eq!(file_rows(&st), vec![odd.clone()]);
    assert!(st.revoke("odd", Some("mia")).expect("revoke"));
    assert!(file_rows(&st).is_empty());
}

#[test]
fn a_missing_or_broken_file_has_no_rows() {
    let st = store("broken");
    assert!(st.rows().is_empty());
    fs::create_dir_all(st.path().parent().expect("a folder")).expect("folder");
    fs::write(st.path(), "{not json").expect("write");
    assert!(st.rows().is_empty());
    assert!(st.find("hn_short").is_none());
    assert!(st.by_name("x").is_none());
}

#[test]
fn concurrent_creates_lose_nothing() {
    let st = store("concurrent");
    let workers: Vec<_> = (0u8..8)
        .map(|n| {
            let st = st.clone();
            std::thread::spawn(move || {
                let name = format!("t{n}");
                st.create(&ask(&name, "viewer"), 1000, &mut Bytes(n.wrapping_mul(16)))
                    .expect("made");
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("a worker");
    }
    assert_eq!(st.rows().len(), 8);
}

#[test]
fn the_list_line_has_eight_fields() {
    let row = TokenRecord {
        id: "AAECAwQF".into(),
        name: "ci".into(),
        owner: "HOME_mia".into(),
        realm: "domain".into(),
        role: "viewer".into(),
        hash: "0".repeat(64),
        created: 10,
        expires: 20,
        scopes: Vec::new(),
    };
    assert_eq!(
        list_line(&row, 19),
        "AAECAwQF\tci\tHOME_mia\tdomain\tviewer\t10\t20\tactive"
    );
    assert_eq!(
        list_line(&row, 20),
        "AAECAwQF\tci\tHOME_mia\tdomain\tviewer\t10\t20\texpired"
    );
}
