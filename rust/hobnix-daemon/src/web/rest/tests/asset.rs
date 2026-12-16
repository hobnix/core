//! `GET /api/pkg/asset/<repo>/<name>/<file>`: how the path becomes a route, and the answer with its two policies.

use super::poster::fetched;
use super::*;

#[test]
fn the_parts_are_decoded_one_by_one_and_the_file_is_what_follows_the_name() {
    let route = |path: &str| serde_json::to_value(asset_route(path)).unwrap();
    let asset = |repo: &str, name: &str, picture: &str| json!({"file": "pkg-asset", "repo": repo, "name": name, "picture": picture});
    assert_eq!(
        route("/api/pkg/asset/official/jellyfin/icon.svg"),
        asset("official", "jellyfin", "icon.svg")
    );
    assert_eq!(
        route("/api/pkg/asset/official/jellyfin/shots/a%20b.png"),
        asset("official", "jellyfin", "shots/a b.png")
    );
    assert_eq!(
        route("/api/pkg/asset/official/jellyfin/shots%2Fa.png"),
        asset("official", "jellyfin", "shots/a.png")
    );
    for short in [
        "/api/pkg/asset/",
        "/api/pkg/asset/official",
        "/api/pkg/asset/official/jellyfin",
    ] {
        assert_eq!(route(short), asset("", "", ""), "{short}");
    }
}

#[tokio::test]
async fn a_picture_carries_the_policy_of_the_page_and_its_own() {
    let changes = changes("asset-ok");
    let reply: &'static str = Box::leak(
        format!(
            r#"{{"result":"file","content_type":"image/svg+xml","headers":[["Content-Security-Policy","default-src 'none'; sandbox"],["Content-Disposition","inline; filename=\"icon.svg\""]],"data":"{}"}}"#,
            hobnix_core::pair::b64(b"<svg/>")
        )
        .into_boxed_str(),
    );
    let asked = daemon(&changes.daemon_socket, reply);
    let response = fetched(
        &changes,
        get("/api/pkg/asset/official/jellyfin/icon.svg", true),
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.body().as_ref(), b"<svg/>");
    assert_eq!(response.headers()["content-type"], "image/svg+xml");
    assert_eq!(
        response.headers()["content-disposition"],
        "inline; filename=\"icon.svg\""
    );
    let policies: Vec<_> = response
        .headers()
        .get_all("content-security-policy")
        .iter()
        .collect();
    assert_eq!(policies.len(), 2);
    assert_eq!(policies[1], "default-src 'none'; sandbox");
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""file":"pkg-asset""#) && line.contains(r#""picture":"icon.svg""#),
        "{line}"
    );
}

#[tokio::test]
async fn without_a_session_it_is_a_401() {
    let changes = changes("asset-401");
    let asked = daemon(&changes.daemon_socket, OK);
    let response = fetched(
        &changes,
        get("/api/pkg/asset/official/jellyfin/icon.svg", false),
    )
    .await;
    assert_eq!(response.status(), 401);
    assert!(asked.try_recv().is_err());
}
