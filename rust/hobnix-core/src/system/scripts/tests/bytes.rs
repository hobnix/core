//! `hs sys <words>` as bytes (a picture of a package): the limit, an exit code that is not 0 and nothing printed.

use super::*;
use std::os::unix::fs::PermissionsExt;

/// An `hs` that prints what its second word after `sys` asks for: a few bytes with a zero in them, a lot, nothing, or fails after
/// printing something.
fn fake_hs(scripted: &Scripted) -> String {
    let path = scripted.folder.0.join("fake-hs");
    fs::write(
        &path,
        "#!/bin/sh\ncase \"$3\" in\n small) printf '\\211PNG\\000\\377' ;;\n big) head -c 5000 /dev/zero ;;\n none) ;;\n bad) printf 'x'; exit 3 ;;\nesac\n",
    )
    .expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    path.display().to_string()
}

fn bytes(adapter: &BashScripts, word: &str, limit: usize) -> Option<Vec<u8>> {
    adapter.sys_bytes(&["pkg".to_owned(), word.to_owned()], "anna", limit)
}

#[test]
fn the_bytes_come_whole_and_what_is_too_big_or_failed_or_empty_is_none() {
    let scripted = Scripted::new("sys-bytes");
    let hs = fake_hs(&scripted);
    let adapter = scripted.adapter(&[("HS_WEB_HS", hs.as_str())]);
    assert_eq!(
        bytes(&adapter, "small", 100),
        Some(vec![137, b'P', b'N', b'G', 0, 255])
    );
    assert_eq!(bytes(&adapter, "small", 6).map(|data| data.len()), Some(6));
    assert_eq!(bytes(&adapter, "small", 5), None);
    assert_eq!(bytes(&adapter, "big", 4999), None);
    assert_eq!(
        bytes(&adapter, "big", 5000).map(|data| data.len()),
        Some(5000)
    );
    assert_eq!(bytes(&adapter, "none", 100), None);
    assert_eq!(bytes(&adapter, "bad", 100), None);
}
