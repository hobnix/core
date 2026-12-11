//! The POST routes of the group, in the order of `do_POST` of scripts/web-serve.py: the origin, the body, the gate of the session
//! operations, then the form of each route.

use super::body::{Parsed, json_body, same_origin};
use super::{Asker, Out, Route, browser, csrf, session_cookie};
use crate::web::client::Client;
use hobnix_core::api::socket::{Password, Presented, SigninRequest};
use hyper::HeaderMap;
use hyper::body::Bytes;
use serde_json::{Map, Value};

pub(super) async fn post(
    route: Route,
    headers: &HeaderMap,
    raw: Option<Bytes>,
    client: &Client,
    asked: &Asker<'_>,
) -> Out {
    let close = raw.is_none();
    if !same_origin(headers) {
        return Out::error(403, "origin");
    }
    let mut out = dispatch(route, headers, raw.as_deref(), client, asked).await;
    out.close = close;
    out
}

async fn dispatch(
    route: Route,
    headers: &HeaderMap,
    raw: Option<&[u8]>,
    client: &Client,
    asked: &Asker<'_>,
) -> Out {
    let cookie = session_cookie(headers);
    let client = client.address.clone();
    let body = match json_body(headers, raw) {
        Parsed::Object(map) => map,
        Parsed::Missing => {
            return match route {
                Route::SessionsEnd | Route::SessionsEndOthers => {
                    gate_first(cookie, headers, client, asked).await
                }
                Route::Login | Route::Setup | Route::Logout | Route::Session | Route::Sessions => {
                    Out::bad_body()
                }
            };
        }
    };
    match route {
        Route::Login => login(&body, cookie, headers, client, asked).await,
        Route::Setup => setup(&body, cookie, headers, client, asked).await,
        Route::Logout => {
            asked
                .ask(SigninRequest::Logout {
                    cookie,
                    csrf: csrf(headers),
                })
                .await
        }
        Route::SessionsEnd | Route::SessionsEndOthers => {
            let Some(cookie) = cookie else {
                return Out::not_signed_in();
            };
            let csrf = csrf(headers);
            asked
                .ask(if route == Route::SessionsEnd {
                    SigninRequest::SessionsEnd {
                        cookie,
                        csrf,
                        id: body.get("id").and_then(Value::as_str).map(str::to_owned),
                        client,
                    }
                } else {
                    SigninRequest::SessionsEndOthers {
                        cookie,
                        csrf,
                        client,
                    }
                })
                .await
        }
        Route::Session | Route::Sessions => Out::error(404, "unknown"),
    }
}

/// A session operation with a body that is no JSON object: the gate of `do_POST` (a session and its CSRF token) still answers first. An
/// end of no session asks for exactly that and changes nothing; what it answers past the gate is the 400 of the body.
async fn gate_first(
    cookie: Option<Presented>,
    headers: &HeaderMap,
    client: String,
    asked: &Asker<'_>,
) -> Out {
    let Some(cookie) = cookie else {
        return Out::not_signed_in();
    };
    let probe = asked
        .ask(SigninRequest::SessionsEnd {
            cookie,
            csrf: csrf(headers),
            id: None,
            client,
        })
        .await;
    if matches!(probe.status, 401 | 403 | 503) {
        probe
    } else {
        Out::bad_body()
    }
}

const LOGIN_FORM: &str = "Enter a user name and a password.";
const SETUP_FORM: &str = "Enter the code from the console and a new password.";

async fn login(
    body: &Map<String, Value>,
    cookie: Option<Presented>,
    headers: &HeaderMap,
    client: String,
    asked: &Asker<'_>,
) -> Out {
    let text = |key: &str| body.get(key).and_then(Value::as_str);
    let (Some(realm), Some(user), Some(password)) = (text("realm"), text("user"), text("password"))
    else {
        return Out::error(400, LOGIN_FORM);
    };
    let Some(password) = Password::new(password) else {
        return Out::error(400, LOGIN_FORM);
    };
    asked
        .ask(SigninRequest::Login {
            realm: realm.to_owned(),
            user: user.to_owned(),
            password,
            client,
            ua: browser(headers),
            cookie,
        })
        .await
}

async fn setup(
    body: &Map<String, Value>,
    cookie: Option<Presented>,
    headers: &HeaderMap,
    client: String,
    asked: &Asker<'_>,
) -> Out {
    let text = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .and_then(Presented::new)
    };
    let (Some(token), Some(password)) = (text("token"), text("password")) else {
        return Out::error(400, SETUP_FORM);
    };
    asked
        .ask(SigninRequest::Setup {
            token,
            password,
            client,
            ua: browser(headers),
            cookie,
        })
        .await
}
