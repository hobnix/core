//! The posters: the name rule of `_poster`, the folder the real path must stay in, and the size limit.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::AuthSettings;
use crate::web_socket::auth::features::FeatureSettings;
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::Credential;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::pair::unb64;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use hobnix_core::system::{Config, Host};

mod asset;

struct World {
    folder: PathBuf,
    signin: Signin,
    files: Files,
    calls: Changes,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-files-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::create_dir_all(folder.join("posters")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    let now = now_seconds();
    let sessions = serde_json::json!({
        session_hash("anna-token"): {"user": "anna", "realm": "local", "role": "viewer", "created": now, "seen": now},
        session_hash("root-token"): {"user": "root", "realm": "local", "role": "admin", "created": now, "seen": now},
    });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            "HS_STATE_DIR" => file(""),
            "HS_CAPABILITIES_FILE" => file("capabilities"),
            "HS_DOCS_OUT" => file("docs"),
            _ => None,
        }
    };
    let page = PagePlaces::from_vars(vars, &folder);
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        page.clone(),
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    let calls = Changes::default();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts {
            sys_bytes: asset::PICTURES.to_vec(),
            changes: calls.clone(),
            ..FakeScripts::default()
        }),
    );
    World {
        files: Files::from_vars(vars, FeatureSettings::from_vars(vars), page, host),
        calls,
        folder,
        signin,
    }
}

fn ask(world: &World, token: &str, name: &str) -> FileOutcome {
    route(
        world,
        token,
        FileRoute::Poster {
            name: name.to_owned(),
        },
    )
}

fn route(world: &World, token: &str, route: FileRoute) -> FileOutcome {
    let credential = serde_json::from_value::<Credential>(
        serde_json::json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
    )
    .expect("credential");
    world.files.answer(
        &world.signin,
        &FileRequest {
            credential,
            client: "192.168.1.5".to_owned(),
            route,
        },
    )
}

fn is_missing(outcome: &FileOutcome) -> bool {
    matches!(outcome, FileOutcome::Answer { code: 404, body } if body["error"] == "no such poster")
}

#[test]
fn the_name_rule_is_the_pattern_of_python() {
    for good in [
        "poster-a.png",
        "poster-A_b-1.x.png",
        &format!("poster-{}.png", "a".repeat(120)),
    ] {
        assert!(is_poster_name(good), "{good}");
    }
    for bad in [
        "poster-.png",
        "poster-a.PNG",
        "poster-a.png ",
        "poster-a b.png",
        "poster-a..b.png",
        "poster-a/b.png",
        "post-a.png",
        "../poster-a.png",
        &format!("poster-{}.png", "a".repeat(121)),
        "poster-\u{e9}.png",
        "",
    ] {
        assert!(!is_poster_name(bad), "{bad}");
    }
}

#[test]
fn a_poster_comes_as_base64_with_its_headers_and_no_session_is_refused() {
    let world = world("ok");
    std::fs::write(
        world.folder.join("posters/poster-a.png"),
        [137, 80, 78, 71, 1],
    )
    .unwrap();
    match ask(&world, "anna-token", "poster-a.png") {
        FileOutcome::File {
            content_type,
            headers,
            data,
        } => {
            assert_eq!(content_type, "image/png");
            assert_eq!(unb64(&data).unwrap(), [137, 80, 78, 71, 1]);
            assert_eq!(
                headers,
                [
                    (
                        "Content-Disposition".to_owned(),
                        "inline; filename=\"poster-a.png\"".to_owned()
                    ),
                    (
                        "Cache-Control".to_owned(),
                        "private, max-age=300".to_owned()
                    ),
                ]
            );
        }
        other @ (FileOutcome::Answer { .. } | FileOutcome::Refused { .. }) => panic!("{other:?}"),
    }
    assert!(matches!(
        ask(&world, "stranger", "poster-a.png"),
        FileOutcome::Refused { .. }
    ));
}

#[test]
fn what_is_not_there_or_leaves_the_folder_is_a_404() {
    let world = world("gone");
    std::fs::write(world.folder.join("secret.png"), [1]).unwrap();
    std::fs::create_dir(world.folder.join("posters/poster-dir.png")).unwrap();
    std::os::unix::fs::symlink(
        world.folder.join("secret.png"),
        world.folder.join("posters/poster-link.png"),
    )
    .unwrap();
    for name in [
        "poster-none.png",
        "poster-dir.png",
        "poster-link.png",
        "../secret.png",
        "x",
    ] {
        assert!(is_missing(&ask(&world, "anna-token", name)), "{name}");
    }
}

#[test]
fn a_file_over_the_limit_is_a_404_and_one_at_the_limit_is_sent() {
    let world = world("big");
    let size = usize::try_from(MAX_BYTES).unwrap();
    std::fs::write(world.folder.join("posters/poster-edge.png"), vec![7; size]).unwrap();
    std::fs::write(
        world.folder.join("posters/poster-over.png"),
        vec![7; size + 1],
    )
    .unwrap();
    assert!(matches!(
        ask(&world, "anna-token", "poster-edge.png"),
        FileOutcome::File { .. }
    ));
    assert!(is_missing(&ask(&world, "anna-token", "poster-over.png")));
}

fn page(lang: &str, slug: &str) -> FileRoute {
    FileRoute::DocsPage {
        lang: lang.to_owned(),
        slug: slug.to_owned(),
    }
}

fn error_of(outcome: &FileOutcome) -> (u16, String) {
    match outcome {
        FileOutcome::Answer { code, body } => {
            (*code, body["error"].as_str().unwrap_or_default().to_owned())
        }
        other @ (FileOutcome::File { .. } | FileOutcome::Refused { .. }) => panic!("{other:?}"),
    }
}

#[test]
fn the_guides_need_the_capability_and_a_session() {
    let world = world("docs-off");
    let off = (404, "the documentation page is switched off".to_owned());
    assert_eq!(
        error_of(&route(&world, "anna-token", FileRoute::DocsIndex)),
        off
    );
    assert_eq!(
        error_of(&route(&world, "anna-token", FileRoute::DocsUnknown)),
        off
    );
    assert!(matches!(
        route(&world, "stranger", FileRoute::DocsIndex),
        FileOutcome::Refused { .. }
    ));
}

#[test]
fn the_index_a_page_and_what_is_unknown() {
    let world = world("docs-on");
    std::fs::write(world.folder.join("capabilities"), "docs\n").unwrap();
    let say = |route: FileRoute| route_answer(&world, route);
    assert_eq!(
        error_of(&say(FileRoute::DocsIndex)),
        (404, "not built".to_owned())
    );
    std::fs::create_dir_all(world.folder.join("docs/de")).unwrap();
    std::fs::write(world.folder.join("docs/index.json"), "{\"langs\": {}}").unwrap();
    std::fs::write(world.folder.join("docs/de/a-b.md"), "# T\n").unwrap();
    let seen = |outcome: FileOutcome| match outcome {
        FileOutcome::File {
            content_type,
            headers,
            data,
        } => (content_type, headers, unb64(&data).unwrap()),
        other @ (FileOutcome::Answer { .. } | FileOutcome::Refused { .. }) => panic!("{other:?}"),
    };
    let no_cache = vec![("Cache-Control".to_owned(), "no-cache".to_owned())];
    assert_eq!(
        seen(say(FileRoute::DocsIndex)),
        (
            "application/json".to_owned(),
            no_cache.clone(),
            b"{\"langs\": {}}".to_vec()
        )
    );
    assert_eq!(
        seen(say(page("de", "a-b"))),
        (
            "text/markdown; charset=utf-8".to_owned(),
            no_cache,
            b"# T\n".to_vec()
        )
    );
    assert_eq!(
        error_of(&say(page("de", "gone"))),
        (404, "no such page".to_owned())
    );
    for odd in [
        page("fr", "a-b"),
        page("de", "../x"),
        page("de", "A"),
        FileRoute::DocsUnknown,
    ] {
        assert_eq!(error_of(&say(odd)), (404, "unknown".to_owned()));
    }
    let search = say(FileRoute::DocsSearch {
        text: "t".to_owned(),
        lang: String::new(),
    });
    assert_eq!(
        search,
        FileOutcome::Answer {
            code: 200,
            body: serde_json::json!({"hits": []})
        }
    );
}

fn route_answer(world: &World, route: FileRoute) -> FileOutcome {
    self::route(world, "anna-token", route)
}
