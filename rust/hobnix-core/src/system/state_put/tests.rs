use super::*;
use std::os::unix::fs::symlink;

fn folders() -> (PathBuf, PathBuf, PathBuf) {
    let base = crate::temp::unique_dir("hobnix-state-put");
    fs::remove_dir_all(&base).unwrap_or_default();
    let top = base.join("top");
    fs::create_dir_all(&top).expect("top");
    let source = base.join("source");
    fs::write(&source, "new\n").expect("source");
    (base, top, source)
}

#[test]
fn a_path_with_a_dot_part_or_no_name_is_refused() {
    let (base, top, source) = folders();
    for rel in ["", "/", "..", "a/../b", "./a"] {
        assert!(put(&source, &top, rel, "s").is_err(), "{rel}");
        assert!(same(&source, &top, rel).is_err(), "{rel}");
    }
    assert!(put(&source, &top, "a", "x/y").is_err());
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_missing_folder_is_made_and_the_file_takes_the_mode_of_the_source() {
    let (base, top, source) = folders();
    fs::set_permissions(&source, Permissions::from_mode(0o640)).expect("mode");
    put(&source, &top, "sub/deeper/f", "s").expect("put");
    let file = top.join("sub/deeper/f");
    assert_eq!(fs::read_to_string(&file).expect("read"), "new\n");
    assert_eq!(fs::metadata(&file).expect("file").mode() & 0o777, 0o640);
    assert_eq!(
        fs::metadata(top.join("sub")).expect("sub").mode() & 0o777,
        0o700
    );
    assert!(same(&source, &top, "sub/deeper/f").expect("same"));
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_link_at_the_file_is_replaced_and_its_target_is_not_written() {
    let (base, top, source) = folders();
    let victim = base.join("victim");
    fs::write(&victim, "victim").expect("victim");
    symlink(&victim, top.join("l")).expect("link");
    assert!(!same(&source, &top, "l").expect("same"));
    put(&source, &top, "l", "s3").expect("put");
    assert_eq!(fs::read_to_string(&victim).expect("victim"), "victim");
    assert_eq!(fs::read_to_string(top.join("l")).expect("new"), "new\n");
    assert!(
        fs::symlink_metadata(top.join("l.before-restore-s3"))
            .expect("aside")
            .is_symlink()
    );
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_link_or_a_file_in_the_way_of_a_folder_is_refused() {
    let (base, top, source) = folders();
    symlink(&base, top.join("up")).expect("link");
    fs::write(top.join("plain"), "x").expect("plain");
    assert!(put(&source, &top, "up/x", "s").is_err());
    assert!(put(&source, &top, "plain/x", "s").is_err());
    assert!(!base.join("x").exists());
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_folder_at_the_file_stays() {
    let (base, top, source) = folders();
    fs::create_dir(top.join("d")).expect("folder");
    let error = put(&source, &top, "d", "s").expect_err("refused");
    assert_eq!(error.to_string(), "d is a folder there");
    assert!(top.join("d").is_dir());
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_huge_file_is_not_read_to_compare_or_to_replace() {
    let (base, top, source) = folders();
    File::create(top.join("big"))
        .and_then(|file| file.set_len(1 << 40))
        .expect("sparse");
    assert!(!same(&source, &top, "big").expect("same"));
    put(&source, &top, "big", "s2").expect("put");
    assert_eq!(fs::read_to_string(top.join("big")).expect("new"), "new\n");
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_source_of_more_than_one_chunk_is_copied_and_compared_whole() {
    let (base, top, source) = folders();
    let mut content = vec![0_u8; CHUNK * 3 + 7];
    fs::write(&source, &content).expect("big source");
    put(&source, &top, "f", "s").expect("put");
    assert!(same(&source, &top, "f").expect("same"));
    if let Some(last) = content.last_mut() {
        *last = 1;
    }
    fs::write(&source, &content).expect("changed source");
    assert!(!same(&source, &top, "f").expect("same"));
    fs::remove_dir_all(base).unwrap_or_default();
}

#[test]
fn a_missing_state_folder_is_made_closed() {
    let (base, top, source) = folders();
    let fresh = top.join("root/svc");
    put(&source, &fresh, "f", "s").expect("put");
    assert_eq!(fs::metadata(&fresh).expect("made").mode() & 0o777, 0o700);
    fs::remove_dir_all(base).unwrap_or_default();
}
