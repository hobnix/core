//! `GET /api/pkg/asset/...`: the names, the type that the first bytes must confirm, the headers, the role and the memory.

use super::*;
use crate::web_socket::files::asset::{is_file, is_name, picture_type};

const SVG: &[u8] = b"\xef\xbb\xbf \n<SVG xmlns='x'/>";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0";
const WEBP: &[u8] = b"RIFF\x01\x02\x03\x04WEBPVP8 ";
const HTML: &[u8] = b"<html><script>alert(1)</script>";
const BIG: &[u8] = &[b'<'; 300 * 1024 + 1];

/// What `hs sys pkg asset` prints for the words (the folder of the package, the file, the repository).
pub(super) const PICTURES: &[(&str, &[u8])] = &[
    ("pkg asset jellyfin icon.svg --repo official", SVG),
    ("pkg asset jellyfin shots/one.png --repo official", PNG),
    ("pkg asset jellyfin shots/two.webp --repo official", WEBP),
    ("pkg asset jellyfin fake.png --repo official", HTML),
    ("pkg asset jellyfin big.svg --repo official", BIG),
];

fn asked(world: &World, repo: &str, name: &str, picture: &str) -> FileOutcome {
    route_of(world, "root-token", repo, name, picture)
}

fn route_of(world: &World, token: &str, repo: &str, name: &str, picture: &str) -> FileOutcome {
    route(
        world,
        token,
        FileRoute::PkgAsset {
            repo: repo.to_owned(),
            name: name.to_owned(),
            picture: picture.to_owned(),
        },
    )
}

fn seen(outcome: FileOutcome) -> (String, Vec<(String, String)>, Vec<u8>) {
    match outcome {
        FileOutcome::File {
            content_type,
            headers,
            data,
        } => (content_type, headers, unb64(&data).unwrap()),
        other @ (FileOutcome::Answer { .. } | FileOutcome::Refused { .. }) => panic!("{other:?}"),
    }
}

#[test]
fn the_names_follow_the_patterns_of_python() {
    for good in ["a", "official", "my-repo-2", &"a".repeat(41)] {
        assert!(is_name(good), "{good}");
    }
    for bad in [
        "",
        "A",
        "1a",
        "-a",
        "a_b",
        "a.b",
        "a/b",
        "a\n",
        &"a".repeat(42),
    ] {
        assert!(!is_name(bad), "{bad}");
    }
    let long = format!("{}.png", "a".repeat(80));
    for good in [
        "icon.svg",
        "a/b/c/d.png",
        "x.y.webp",
        "_a-b.svg",
        "a..png",
        &long,
    ] {
        assert!(is_file(good), "{good}");
    }
    let too_long = format!("{}.png", "a".repeat(81));
    for bad in [
        ".svg",
        "icon",
        "icon.gif",
        "a/b/c/d/e.png",
        "a//b.png",
        "/a.png",
        "a/.png",
        ".a.png",
        "a/../b.png",
        "a b.png",
        "a.png\n",
        "a.PNG",
        &too_long,
    ] {
        assert!(!is_file(bad), "{bad}");
    }
}

#[test]
fn the_first_bytes_must_say_what_the_name_says() {
    assert_eq!(picture_type("a.svg", SVG), Some("image/svg+xml"));
    assert_eq!(
        picture_type("a.svg", b"<?xml version='1.0'?><svg/>"),
        Some("image/svg+xml")
    );
    assert_eq!(picture_type("a.svg", HTML), None);
    assert_eq!(picture_type("a.svg", b""), None);
    assert_eq!(picture_type("a.png", PNG), Some("image/png"));
    assert_eq!(picture_type("a.png", SVG), None);
    assert_eq!(picture_type("a.webp", WEBP), Some("image/webp"));
    assert_eq!(picture_type("a.webp", b"RIFF\0\0\0\0WEBX"), None);
    assert_eq!(picture_type("a.webp", b"RIFF"), None);
    assert_eq!(picture_type("a.gif", b"GIF89a"), None);
}

#[test]
fn a_picture_comes_with_its_type_and_its_own_sandbox_and_the_run_is_for_the_user() {
    let world = world("asset-ok");
    let (kind, headers, bytes) = seen(asked(&world, "official", "jellyfin", "icon.svg"));
    assert_eq!((kind.as_str(), bytes.as_slice()), ("image/svg+xml", SVG));
    assert_eq!(
        headers,
        [
            (
                "Content-Security-Policy".to_owned(),
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".to_owned()
            ),
            (
                "Content-Disposition".to_owned(),
                "inline; filename=\"icon.svg\"".to_owned()
            ),
        ]
    );
    let (png_kind, png_headers, _) = seen(asked(&world, "official", "jellyfin", "shots/one.png"));
    assert_eq!(png_kind, "image/png");
    assert_eq!(png_headers[1].1, "inline; filename=\"one.png\"");
    assert_eq!(
        seen(asked(&world, "official", "jellyfin", "shots/two.webp")).0,
        "image/webp"
    );
    assert!(
        world.calls.calls()[0]
            .starts_with("sys_bytes pkg asset jellyfin icon.svg --repo official as ")
    );
}

#[test]
fn a_second_ask_is_answered_from_the_memory() {
    let world = world("asset-kept");
    seen(asked(&world, "official", "jellyfin", "icon.svg"));
    seen(asked(&world, "official", "jellyfin", "icon.svg"));
    assert_eq!(world.calls.calls().len(), 1);
}

#[test]
fn what_is_refused_a_wrong_picture_or_too_big_or_unknown_is_a_404() {
    let world = world("asset-404");
    let gone = |outcome: FileOutcome| {
        assert_eq!(error_of(&outcome), (404, "no such picture".to_owned()));
    };
    gone(asked(&world, "official", "jellyfin", "fake.png"));
    gone(asked(&world, "official", "jellyfin", "big.svg"));
    gone(asked(&world, "official", "jellyfin", "none.svg"));
    let before = world.calls.calls().len();
    gone(asked(&world, "Official", "jellyfin", "icon.svg"));
    gone(asked(&world, "official", "jellyfin", "../x.svg"));
    gone(asked(&world, "official", "jellyfin", ""));
    assert_eq!(
        world.calls.calls().len(),
        before,
        "a bad name never starts hs"
    );
    assert!(matches!(
        route_of(&world, "stranger", "official", "jellyfin", "icon.svg"),
        FileOutcome::Refused { .. }
    ));
    // the row `pkg asset` is for an admin: a viewer is refused before hs is asked
    assert!(matches!(
        route_of(&world, "anna-token", "official", "jellyfin", "icon.svg"),
        FileOutcome::Refused { .. }
    ));
    assert_eq!(
        world.calls.calls().len(),
        before,
        "a refused role never starts hs"
    );
}
