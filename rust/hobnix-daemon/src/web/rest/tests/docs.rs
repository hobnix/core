//! `GET /api/docs/...`: how the path and the query become a route, and the answer with its type and `Cache-Control`.

use super::poster::fetched;
use super::*;

#[test]
fn the_path_and_the_query_are_read_as_python_reads_them() {
    let page = |lang: &str, slug: &str| FileRoute::DocsPage {
        lang: lang.to_owned(),
        slug: slug.to_owned(),
    };
    let route = |path: &str, query: &str| serde_json::to_value(docs_route(path, query)).unwrap();
    assert_eq!(route("/api/docs/index", ""), json!({"file": "docs-index"}));
    assert_eq!(
        route("/api/docs/page/de/backup", ""),
        serde_json::to_value(page("de", "backup")).unwrap()
    );
    assert_eq!(
        route("/api/docs/page/d%65/a%2Fb", ""),
        serde_json::to_value(page("de", "a/b")).unwrap()
    );
    assert_eq!(
        route(
            "/api/docs/search",
            "q=gr%C3%B6%C3%9Fe+x&q=second&lang=en&lang="
        ),
        json!({"file": "docs-search", "text": "größe x", "lang": "en"})
    );
    assert_eq!(
        route("/api/docs/search", "q=&lang=de"),
        json!({"file": "docs-search", "text": "", "lang": "de"})
    );
    for other in [
        "/api/docs/",
        "/api/docs/page/de",
        "/api/docs/page/de/a/b",
        "/api/docs/x",
        "/api/docs/index/",
    ] {
        assert_eq!(route(other, ""), json!({"file": "docs-unknown"}), "{other}");
    }
}

#[tokio::test]
async fn a_page_comes_as_markdown_with_no_cache_and_the_search_goes_with_its_query() {
    let changes = changes("docs-ok");
    let reply: &'static str = Box::leak(
        format!(
            r#"{{"result":"file","content_type":"text/markdown; charset=utf-8","headers":[["Cache-Control","no-cache"]],"data":"{}"}}"#,
            hobnix_core::pair::b64("# Größe\n".as_bytes())
        )
        .into_boxed_str(),
    );
    let asked = daemon(&changes.daemon_socket, reply);
    let response = fetched(&changes, get("/api/docs/page/de/backup", true)).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.body().as_ref(), "# Größe\n".as_bytes());
    assert_eq!(
        response.headers()["content-type"],
        "text/markdown; charset=utf-8"
    );
    let cache: Vec<_> = response.headers().get_all("cache-control").iter().collect();
    assert_eq!(cache, ["no-store", "no-cache"]);
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""file":"docs-page""#) && line.contains(r#""slug":"backup""#),
        "{line}"
    );
    let again = fetched(&changes, get("/api/docs/search?q=zfs&lang=en", true)).await;
    assert_eq!(again.status(), 200);
    let search = asked.recv().unwrap();
    assert!(
        search.contains(r#""text":"zfs""#) && search.contains(r#""lang":"en""#),
        "{search}"
    );
}

#[tokio::test]
async fn without_a_session_it_is_a_401() {
    let changes = changes("docs-401");
    let asked = daemon(&changes.daemon_socket, OK);
    let response = fetched(&changes, get("/api/docs/index", false)).await;
    assert_eq!(response.status(), 401);
    assert!(asked.try_recv().is_err());
}
