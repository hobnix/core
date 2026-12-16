//! The search against what `docs_search` of web-serve.py answered for the same files (`golden.json`: the pages, the index and the answers
//! of Python for each case), and the small parts one by one.

use super::*;

fn site(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("hobnixd-docs-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn every_case_gives_what_python_gave() {
    let golden: Value = serde_json::from_str(include_str!("golden.json")).unwrap();
    let folder = site("golden");
    for (path, text) in golden["pages"].as_object().unwrap() {
        std::fs::create_dir_all(folder.join(path).parent().unwrap()).unwrap();
        std::fs::write(folder.join(path), text.as_str().unwrap()).unwrap();
    }
    std::fs::write(folder.join("index.json"), golden["index"].to_string()).unwrap();
    for (case, expected) in golden["cases"].as_object().unwrap() {
        let (query, lang) = case.split_once('|').unwrap();
        let lang = if is_lang(lang) { lang } else { "" };
        assert_eq!(
            Value::Array(search(&folder, query, lang)),
            *expected,
            "{case}"
        );
    }
    std::fs::remove_dir_all(&folder).unwrap_or_default();
}

#[test]
fn the_names_and_the_search_text_follow_the_patterns_of_python() {
    assert!(is_slug("a") && is_slug("0-a") && is_slug(&"a".repeat(101)));
    assert!(!is_slug("") && !is_slug("-a") && !is_slug("A") && !is_slug(&"a".repeat(102)));
    assert!(!is_slug("a_b") && !is_slug("a/b") && !is_slug("a\n"));
    assert!(is_lang("de") && is_lang("en") && !is_lang("fr") && !is_lang(""));
    let folder = site("short");
    assert!(search(&folder, " a ", "").is_empty());
    assert!(search(&folder, &"a".repeat(81), "").is_empty());
    assert!(search(&folder, "backup", "").is_empty());
    std::fs::remove_dir_all(&folder).unwrap_or_default();
}

#[test]
fn lines_end_where_python_ends_them() {
    assert_eq!(lines("a\r\nb\rc\u{2028}d\n"), ["a", "b", "c", "d"]);
    assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
    assert_eq!(lines(""), Vec::<&str>::new());
}

#[test]
fn a_heading_is_one_to_six_marks_a_space_and_its_text_without_closing_marks() {
    assert_eq!(heading_text("## A b ##"), Some("A b"));
    assert_eq!(heading_text("# a #  "), Some("a #"));
    assert_eq!(heading_text("###### six"), Some("six"));
    assert_eq!(heading_text("####### seven"), None);
    assert_eq!(heading_text("#none"), None);
    assert_eq!(heading_text("# "), Some(""));
    assert_eq!(anchor_of("Über Größe & Maß!"), "über-größe--maß");
}
