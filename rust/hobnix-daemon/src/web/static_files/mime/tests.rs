use super::*;

/// `mimetypes.guess_type("/root/" + name)` of Python 3.13 per name: name, type, encoding (`-` for none).
const PYTHON: &str = include_str!("python.tsv");

/// What `_static` makes of Python's type.
fn with_charset(python: &str) -> String {
    if python == "-" {
        "application/octet-stream".to_owned()
    } else if python.starts_with("text/") || python == "image/svg+xml" {
        format!("{python}; charset=utf-8")
    } else {
        python.to_owned()
    }
}

#[test]
fn every_name_of_the_fixture_has_the_type_of_python() {
    let mut count = 0;
    for line in PYTHON.lines() {
        let mut fields = line.split('\t');
        let (Some(name), Some(python)) = (fields.next(), fields.next()) else {
            panic!("a bad line: {line}");
        };
        let path = format!("/root/{name}");
        assert_eq!(
            content_type(Path::new(&path)),
            with_charset(python),
            "{name}"
        );
        count += 1;
    }
    assert!(count > 70, "{count} names");
}

#[test]
fn one_encoding_is_taken_and_in_the_case_given() {
    assert_eq!(content_type(Path::new("a.css.gz.gz")), "application/gzip");
    assert_eq!(
        content_type(Path::new("a.css.Z")),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        content_type(Path::new("a.css.z")),
        "application/octet-stream"
    );
    assert_eq!(
        content_type(Path::new("a.svgz")),
        "image/svg+xml; charset=utf-8"
    );
    assert_eq!(
        content_type(Path::new(".htaccess")),
        "application/octet-stream"
    );
}
