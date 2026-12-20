use super::ssh::{connection_in, parent_of};
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn folder(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "hobnix-machine-{name}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("a folder");
    path
}

pub(super) fn tool_for(file: PathBuf) -> MachineTool {
    MachineTool {
        built_file: file.with_file_name("machine.toml.built"),
        items_files: vec![file.with_file_name("items.gen.json")],
        overlay_file: file.with_file_name("schema.overlay.json"),
        stamp_file: file.with_file_name("last-rebuild-rev"),
        seconds_file: file.with_file_name("last-rebuild-seconds"),
        admin_user_file: PathBuf::from("/nonexistent/admin-user"),
        site_name_file: PathBuf::from("/nonexistent/site-name"),
        zoneinfo: vec![PathBuf::from("/nonexistent/zoneinfo")],
        file,
        proc_root: PathBuf::from("/nonexistent"),
        search_path: OsString::from("/nonexistent"),
        session_override: None,
        connection: None,
        ssh_keygen: None,
        journalctl: None,
        example: (
            None,
            None,
            PathBuf::from("/nonexistent/machine.toml.example"),
        ),
        generated: PathBuf::from("/nonexistent/generated"),
        places: write::Places {
            file: PathBuf::from("/nonexistent/machine.toml"),
            state: PathBuf::from("/nonexistent"),
            cache: None,
        },
    }
}

fn keys_of(text: &str) -> Result<Option<Vec<String>>, SystemError> {
    let folder = folder("keys");
    let file = folder.join("machine.toml");
    fs::write(&file, text).expect("a file");
    let found = tool_for(file).ssh_keys();
    drop(fs::remove_dir_all(folder));
    found
}

#[test]
fn the_keys_are_read_in_the_order_of_the_file() {
    let found = keys_of(
        "hostName = \"h\"\nsshKeys = [\n  \"ssh-ed25519 AAAA a@pc\",\n  \"ssh-rsa BBBB\",\n]\n",
    );
    assert_eq!(
        found.expect("read"),
        Some(vec![
            "ssh-ed25519 AAAA a@pc".to_string(),
            "ssh-rsa BBBB".to_string()
        ])
    );
}

#[test]
fn a_file_without_the_list_has_none_and_a_commented_one_too() {
    assert_eq!(keys_of("hostName = \"h\"\n").expect("read"), None);
    assert_eq!(
        keys_of("# sshKeys = [\"ssh-rsa A\"]\n").expect("read"),
        None
    );
}

#[test]
fn an_empty_list_is_a_list() {
    assert_eq!(keys_of("sshKeys = []\n").expect("read"), Some(Vec::new()));
}

#[test]
fn a_file_that_is_not_toml_or_a_list_of_texts_is_unparsable() {
    for text in ["sshKeys = [", "sshKeys = \"one\"\n", "sshKeys = [1, 2]\n"] {
        let error = keys_of(text).expect_err(text);
        assert!(
            error.to_string().contains("cannot be read"),
            "{text}: {error}"
        );
    }
}

#[test]
fn a_file_that_is_not_there_is_not_found() {
    let error = tool_for(PathBuf::from("/nonexistent/machine.toml"))
        .ssh_keys()
        .expect_err("no file");
    assert!(error.to_string().contains("not found"), "{error}");
}

#[test]
fn the_connection_is_found_in_an_environment_text() {
    assert_eq!(
        connection_in(b"HOME=/root\0SSH_CONNECTION=10.0.0.2 5555 10.0.0.1 22\0X=1\0"),
        Some("10.0.0.2 5555 10.0.0.1 22".to_string())
    );
    assert_eq!(connection_in(b"HOME=/root\0"), None);
    assert_eq!(connection_in(b"SSH_CONNECTION=\0"), None);
}

#[test]
fn the_parent_is_the_fourth_word_of_the_stat_line() {
    assert_eq!(parent_of("42 (bash) S 41 42 42 0 -1"), Some(41));
    assert_eq!(parent_of("42 (bash)"), None);
}

#[test]
fn the_last_login_from_that_address_and_port_names_the_session_key() {
    let log = "\
Accepted publickey for root from 10.0.0.2 port 5555 ssh2: ED25519 SHA256:old
Accepted publickey for root from 10.0.0.9 port 5555 ssh2: ED25519 SHA256:other
Accepted password for root from 10.0.0.2 port 5555 ssh2
Accepted publickey for root from 10.0.0.2 port 5555 ssh2: ED25519 SHA256:new
Accepted publickey for root from 10.0.0.2 port 55555 ssh2: ED25519 SHA256:longer
";
    assert_eq!(
        fingerprint_in_log(log, "10.0.0.2", "5555"),
        Some("SHA256:new".to_string())
    );
    assert_eq!(fingerprint_in_log(log, "10.0.0.3", "5555"), None);
}

#[test]
fn the_fingerprint_is_the_second_word_of_the_listing() {
    assert_eq!(
        fingerprint_of("256 SHA256:abc key-a@pc (ED25519)\n"),
        Some("SHA256:abc".to_string())
    );
    assert_eq!(fingerprint_of(""), None);
}

#[test]
fn the_override_stands_in_for_the_detected_key() {
    let mut tool = tool_for(PathBuf::from("/nonexistent"));
    tool.session_override = Some("SHA256:fixed".to_string());
    assert_eq!(
        tool.session_fingerprint().expect("read"),
        Some("SHA256:fixed".to_string())
    );
}

#[test]
fn without_a_connection_the_session_key_is_unknown() {
    let tool = tool_for(PathBuf::from("/nonexistent"));
    assert_eq!(tool.session_fingerprint().expect("read"), None);
}

#[test]
fn a_connection_is_found_in_a_parent_process() {
    let proc_root = folder("proc");
    let own = std::process::id();
    fs::create_dir_all(proc_root.join(own.to_string())).expect("a folder");
    fs::create_dir_all(proc_root.join("7")).expect("a folder");
    fs::write(proc_root.join(own.to_string()).join("environ"), b"A=1\0").expect("environ");
    fs::write(proc_root.join(own.to_string()).join("stat"), "1 (x) S 7 1").expect("stat");
    fs::write(
        proc_root.join("7").join("environ"),
        b"SSH_CONNECTION=1.2.3.4 99 5.6.7.8 22\0",
    )
    .expect("environ");
    let mut tool = tool_for(PathBuf::from("/nonexistent"));
    tool.proc_root = proc_root.clone();
    assert_eq!(tool.connection(), Some("1.2.3.4 99 5.6.7.8 22".to_string()));
    drop(fs::remove_dir_all(proc_root));
}

#[test]
fn the_text_of_the_file_and_of_the_built_copy_is_read_and_a_missing_or_unreadable_one_is_none() {
    let folder = folder("text");
    let file = folder.join("machine.toml");
    let tool = tool_for(file.clone());
    assert_eq!(tool.current_text().expect("answer"), None);
    assert_eq!(tool.built_text().expect("answer"), None);
    fs::write(&file, "hostName = \"hs\"\n").expect("a file");
    fs::write(folder.join("machine.toml.built"), b"\xff\xfe").expect("a file");
    assert_eq!(
        tool.current_text().expect("answer").as_deref(),
        Some("hostName = \"hs\"\n")
    );
    // bytes that are not UTF-8: tomllib refuses them, so nothing waits
    assert_eq!(tool.built_text().expect("answer"), None);
}

#[test]
fn the_options_and_the_overlay_are_read_from_the_first_file_that_is_there() {
    let folder = folder("items");
    let file = folder.join("machine.toml");
    let mut tool = tool_for(file);
    assert_eq!(tool.items_text().expect("answer"), None);
    assert_eq!(tool.overlay_text().expect("answer"), None);
    fs::write(folder.join("items.gen.json"), "{\"items\": []}").expect("a file");
    fs::write(folder.join("schema.overlay.json"), "{}").expect("a file");
    assert_eq!(
        tool.items_text().expect("answer").as_deref(),
        Some("{\"items\": []}")
    );
    assert_eq!(tool.overlay_text().expect("answer").as_deref(), Some("{}"));
    // the first candidate that is a file wins; a folder or a missing name is passed over
    tool.items_files.insert(0, folder.clone());
    tool.items_files.insert(0, folder.join("missing.json"));
    assert_eq!(
        tool.items_text().expect("answer").as_deref(),
        Some("{\"items\": []}")
    );
}

#[test]
fn a_value_of_the_stamp_is_the_text_after_its_key_in_the_first_line_that_starts_so() {
    let folder = folder("stamp");
    let tool = tool_for(folder.join("machine.toml"));
    assert_eq!(tool.rebuild_stamp("rev").expect("answer"), None);
    fs::write(
        folder.join("last-rebuild-rev"),
        "rev=abc\nprev=def\nrev=second\nrevx=no\ndirty=0\n",
    )
    .expect("a file");
    assert_eq!(
        tool.rebuild_stamp("rev").expect("answer").as_deref(),
        Some("abc")
    );
    assert_eq!(
        tool.rebuild_stamp("prev").expect("answer").as_deref(),
        Some("def")
    );
    assert_eq!(
        tool.rebuild_stamp("dirty").expect("answer").as_deref(),
        Some("0")
    );
    assert_eq!(tool.rebuild_stamp("time").expect("answer"), None);
}
