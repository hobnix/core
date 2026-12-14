//! `hobnix token-store`, run as scripts/token.sh runs it: the lines, sentences and exit codes of the `token_store.py` it replaces.

use std::io;
use std::path::PathBuf;
use std::process::{Command, Output};

fn token_file(name: &str) -> io::Result<PathBuf> {
    let folder =
        std::env::temp_dir().join(format!("hobnix-cli-tokens-{}-{name}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    Ok(folder.join("api-tokens.json"))
}

fn store(file: &PathBuf, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_hobnix"))
        .arg("token-store")
        .args(args)
        .env_remove("HOBNIX_LOG")
        .env_remove("HS_STATE_DIR")
        .env("HS_TOKEN_FILE", file)
        .output()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const DASH: [&str; 9] = [
    "create", "--name", "dash", "--owner", "anna", "--realm", "domain", "--role", "viewer",
];

#[test]
fn create_list_find_revoke() -> io::Result<()> {
    let file = token_file("life")?;
    let made = store(&file, &DASH)?;
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let line = text(&made.stdout);
    let fields: Vec<&str> = line.trim_end().split('\t').collect();
    assert_eq!(fields.len(), 4, "{line}");
    assert_eq!(fields.first(), Some(&"token"));
    let token = fields.get(1).copied().unwrap_or_default();
    assert!(token.starts_with("hn_") && token.len() == 46);
    assert!(!std::fs::read_to_string(&file)?.contains(token));

    let listed = text(&store(&file, &["list"])?.stdout);
    assert!(
        listed.contains("\tdash\tanna\tdomain\tviewer\t") && listed.ends_with("\tactive\n"),
        "{listed}"
    );
    assert_eq!(text(&store(&file, &["list", "--owner", "mia"])?.stdout), "");
    assert_eq!(text(&store(&file, &["find", "dash"])?.stdout), listed);
    assert_eq!(store(&file, &["find", "nope"])?.status.code(), Some(1));
    assert_eq!(
        store(&file, &["revoke", "dash", "--owner", "mia"])?
            .status
            .code(),
        Some(1)
    );
    assert_eq!(store(&file, &["revoke", "dash"])?.status.code(), Some(0));
    assert_eq!(store(&file, &["revoke", "dash"])?.status.code(), Some(1));
    Ok(())
}

#[test]
fn a_refusal_is_its_sentence_alone_on_standard_error() -> io::Result<()> {
    let file = token_file("refusal")?;
    store(&file, &DASH)?;
    let again = store(&file, &DASH)?;
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(
        text(&again.stderr),
        "There is a token with this name already.\n"
    );
    assert!(again.stdout.is_empty());
    let mut validate = DASH.to_vec();
    validate[0] = "validate";
    validate[2] = "other";
    validate.extend(["--days", "366"]);
    let long = store(&file, &validate)?;
    assert_eq!(long.status.code(), Some(1));
    assert_eq!(
        text(&long.stderr),
        "A token lives 1 to 365 days (default 90); there is no token without an expiry.\n"
    );
    validate.truncate(9);
    assert_eq!(store(&file, &validate)?.status.code(), Some(0));
    Ok(())
}

#[test]
fn wrong_words_are_a_usage_line_and_exit_2() -> io::Result<()> {
    let file = token_file("usage")?;
    for words in [
        &["create", "--name", "x"][..],
        &["list", "--bogus", "x"],
        &["find"],
        &["frob"],
        &[],
    ] {
        let output = store(&file, words)?;
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        assert!(text(&output.stderr).starts_with("usage: hobnix token-store"));
    }
    assert!(!file.exists());
    Ok(())
}
