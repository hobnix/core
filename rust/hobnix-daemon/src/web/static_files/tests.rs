use super::*;
use std::fs;
use std::path::PathBuf;

/// A frontend folder with index.html, an asset and a file outside it; removed on drop.
struct Frontend(PathBuf);

impl Frontend {
    fn new(name: &str) -> Frontend {
        let base =
            std::env::temp_dir().join(format!("hobnix-static-{name}-{}", std::process::id()));
        let _gone = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("dist/assets")).unwrap();
        fs::write(
            base.join("dist/index.html"),
            "<meta name=\"hs-hello\" content=\"\" />",
        )
        .unwrap();
        fs::write(base.join("dist/assets/app.js"), "x").unwrap();
        fs::write(base.join("dist/logo.SVG"), "<svg/>").unwrap();
        fs::write(base.join("secret.txt"), "no").unwrap();
        Frontend(base)
    }

    fn root(&self) -> PathBuf {
        self.0.join("dist")
    }
}

impl Drop for Frontend {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

fn file(found: Found) -> (Vec<u8>, &'static str, bool, bool) {
    match found {
        Found::File {
            data,
            content_type,
            is_index,
            is_asset,
        } => (data, content_type, is_index, is_asset),
        other @ (Found::Missing | Found::NotBuilt) => panic!("not a file: {other:?}"),
    }
}

#[test]
fn a_file_has_its_type_and_an_asset_is_immutable() {
    let frontend = Frontend::new("file");
    assert_eq!(
        file(find(&frontend.root(), "/assets/app.js")),
        (b"x".to_vec(), "text/javascript; charset=utf-8", false, true)
    );
    assert_eq!(
        file(find(&frontend.root(), "/logo.SVG")).1,
        "image/svg+xml; charset=utf-8"
    );
    let index = file(find(&frontend.root(), "/index.html"));
    assert_eq!(
        (index.1, index.2, index.3),
        ("text/html; charset=utf-8", true, false)
    );
}

#[test]
fn an_unknown_path_gets_index_html_and_a_missing_file_is_404() {
    let frontend = Frontend::new("missing");
    for path in ["/", "/disks/bulk", "/../secret", "/assets"] {
        assert!(file(find(&frontend.root(), path)).2, "{path}");
    }
    for path in [
        "/assets/missing.js",
        "/nothing.png",
        "/../secret.txt",
        "/assets/sub",
    ] {
        assert_eq!(find(&frontend.root(), path), Found::Missing, "{path}");
    }
    assert_eq!(find(&frontend.0.join("none"), "/"), Found::NotBuilt);
}

#[test]
fn types_follow_mimetypes() {
    assert_eq!(content_type(Path::new("a.woff2")), "font/woff2");
    assert_eq!(
        content_type(Path::new("a.js.gz")),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(content_type(Path::new("a.map")), "application/octet-stream");
    assert_eq!(
        content_type(Path::new(".htaccess")),
        "application/octet-stream"
    );
}

#[test]
fn unquote_is_that_of_python() {
    assert_eq!(unquote("/a%20b%2Fc"), "/a b/c");
    assert_eq!(unquote("/%C3%A9%zz%4"), "/\u{e9}%zz%4");
    assert_eq!(unquote("/%C3a%A9"), "/\u{fffd}a\u{fffd}");
}

#[test]
fn the_first_empty_meta_is_replaced() {
    let page = b"<head><meta name=\"hs-hello\" content=\"\"\n/><meta name=\"hs-hello\" content=\"\"></head>";
    let out = with_meta(page, "<meta X>");
    assert_eq!(
        out,
        b"<head><meta X><meta name=\"hs-hello\" content=\"\"></head>".to_vec()
    );
    assert_eq!(with_meta(b"none", "<meta X>"), b"none".to_vec());
}

#[test]
fn a_symlink_out_of_the_root_is_not_followed() {
    let frontend = Frontend::new("symlink");
    let root = frontend.root();
    std::os::unix::fs::symlink(frontend.0.join("secret.txt"), root.join("leak.txt")).unwrap();
    std::os::unix::fs::symlink(&frontend.0, root.join("up")).unwrap();
    std::os::unix::fs::symlink("index.html", root.join("inside.html")).unwrap();
    assert_eq!(find(&root, "/leak.txt"), Found::Missing);
    assert_eq!(find(&root, "/up/secret.txt"), Found::Missing);
    assert!(file(find(&root, "/inside.html")).2);
}

#[test]
fn a_percent_encoded_traversal_is_decoded_and_stays_inside() {
    let frontend = Frontend::new("encoded");
    for raw in [
        "/%2e%2e/secret.txt",
        "/%2E%2E/secret.txt",
        "/assets/%2e%2e/%2e%2e/secret.txt",
        "/..%2fsecret.txt",
    ] {
        assert_eq!(
            find(&frontend.root(), &unquote(raw)),
            Found::Missing,
            "{raw}"
        );
    }
}
