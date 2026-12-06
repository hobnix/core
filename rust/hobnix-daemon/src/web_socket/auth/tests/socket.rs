//! The `auth` operation straight on the web socket (#1430 step 4b): the line hobnix-web writes and the answer it reads.

use super::bearer::{DAY, api_token, now, tokens};
use super::*;
use crate::web::daemon;
use crate::web_socket::{Exchange, Facts, WebUser, serve};
use hobnix_core::api::socket::Request;
use hobnix_core::auth::token_id;
use hobnix_core::system::Host;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// Serves `world`'s sign-in on `web.sock` in its folder; the server stops when the sender is dropped.
fn serve_world(world: World) -> (PathBuf, PathBuf, watch::Sender<bool>) {
    let World { folder, signin } = world;
    let socket = folder.join("web.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let listener = tokio::net::UnixListener::from_std(listener).expect("tokio");
    let own = fs::metadata(&folder).expect("meta");
    let user = WebUser {
        uid: own.uid(),
        gid: own.gid(),
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    );
    let facts = Facts::new(folder.join("state.db"), Duration::from_secs(5), host);
    let page = PagePlaces::from_vars(|_| None, &folder);
    let exchange = Arc::new(Exchange::new(page, facts).with_signin(Some(signin)));
    let (stop, shutdown) = watch::channel(false);
    tokio::spawn(serve(
        listener,
        user,
        exchange,
        shutdown,
        Journal::new(Level::Error),
    ));
    (folder, socket, stop)
}

/// The answer to one `auth` line, as JSON.
async fn auth(socket: &Path, credential: Value, words: &[&str], change: bool) -> Value {
    let mut line = json!({"client": "192.168.1.5", "words": words, "change": change});
    line["credential"] = credential;
    let request = Request::Auth(serde_json::from_value(line).expect("request"));
    daemon::ask(socket.to_path_buf(), request)
        .await
        .expect("answer")
}

#[tokio::test]
async fn the_auth_operation_answers_on_the_socket() {
    let world = world("socket", "signin").unwrap();
    let (good, viewer) = (api_token(11), api_token(12));
    tokens(
        &world,
        &[
            (&good, "adminuser", "admin", now() + DAY),
            (&viewer, "adminuser", "viewer", now() + DAY),
        ],
    );
    let (folder, socket, _stop) = serve_world(world);
    let bearer = |token: &str| json!({"kind": "bearer", "header": format!("Bearer {token}")});

    let allowed = auth(&socket, bearer(&good), &["ct", "restart", "web"], true).await;
    assert_eq!(
        allowed,
        json!({"outcome": "allowed", "user": "adminuser", "realm": "local", "role": "admin",
               "actor": format!("adminuser_via_token_{}", token_id(&good))})
    );

    let wrong = format!("{}{}", good.get(..11).unwrap(), "C".repeat(35));
    let bad = auth(&socket, bearer(&wrong), &["ct", "list"], false).await;
    assert_eq!(bad["outcome"], "refused");
    assert_eq!(bad["status"], 401);
    assert_eq!(bad["error"], "That token is not valid.");
    assert_eq!(bad["bearer"], true);

    let low = auth(&socket, bearer(&viewer), &["system", "reboot"], false).await;
    assert_eq!(low["status"], 403);
    assert_eq!(
        low["error"],
        "Your role (viewer) may not do this. It needs admin."
    );
    assert_eq!(low["required"], "admin");
    assert_eq!(low["role"], "viewer");

    let login = json!({"op": "login", "realm": "domain", "user": "anna", "password": PASSWORD,
                       "client": "192.168.1.5", "ua": "Firefox"});
    let answer = daemon::ask(socket.clone(), Request::Signin(request(login)))
        .await
        .expect("login");
    let cookie = token(&serde_json::from_value(answer).expect("signin answer"));
    let session = auth(
        &socket,
        json!({"kind": "cookie", "token": cookie}),
        &["ct", "list"],
        false,
    )
    .await;
    assert_eq!(session["outcome"], "allowed");
    assert_eq!(session["role"], "viewer");
    assert_eq!(session["actor"], "HOME_anna");

    let gone = auth(&socket, json!({"kind": "cookie", "token": "x"}), &[], false).await;
    assert_eq!(gone["status"], 401);
    assert_eq!(gone["error"], "not signed in");
    fs::remove_dir_all(&folder).unwrap_or_default();
}
