//! A passkey session authorizes `/api` as the bearer does, behind Origin and CSRF on
//! mutations; CORS lets the SPA in. Every TS case is ported; the session comes from the real ceremonies
//! (`auth_support`), as TS's `signIn` makes it.

use crate::tests::api_support;
use crate::tests::auth_support;

use crate::api::auth::sessions::SESSION_SECONDS;
use crate::store::sessions::{NewSession, add_worker};
use api_support::{KEY, ORIGIN, T0, TOKEN, audit_rows};
use auth_support::Server;
use axum::http::{Method, StatusCode};

const PROJECT: &str = "%2Ftest%2Fworkspace";

/// The API with session `w1` added, as the TS suite's `beforeEach` serves it.
fn serve() -> Server {
    Server::with(None, |f, _| {
        add_worker(
            &f.open_db(),
            KEY,
            NewSession {
                name: "w1",
                pane: None,
                home: None,
                brief: None,
                model: None,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    })
}

fn tickets() -> String {
    format!("/api/tickets?project={PROJECT}")
}

#[tokio::test]
async fn a_signed_in_session_reads_tickets_without_a_bearer() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    let res = s.get(&tickets(), &[("cookie", &login.cookie())]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
}

#[tokio::test]
async fn the_web_fake_harness_overlord_fake_signed_in_signs_nothing_in_on_overlordd() {
    let s = Server::with(None, |_, deps| {
        deps.env = deps.env.clone().with("OVERLORD_FAKE_SIGNED_IN", "1");
    });
    let tickets = s.get(&tickets(), &[]).await;
    let me = s.get("/api/auth/me", &[]).await;
    assert_eq!(
        [tickets.status, me.status],
        [StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED]
    );
}

#[tokio::test]
async fn a_session_mutation_without_origin_or_csrf_is_403_audited_refused() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    let res = s
        .raw(
            Method::POST,
            "/api/sessions/w1/abort",
            &[("cookie", &login.cookie())],
            Some("{}"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let row = &audit_rows(&s.db)[0];
    assert_eq!(row.0.as_deref(), Some("web:user"));
    assert_eq!(row.1, "session.abort");
    assert_eq!(row.2.as_deref(), Some("w1"));
    assert_eq!(row.3, "refused");
}

#[tokio::test]
async fn a_session_write_the_guard_refuses_is_403_on_a_route_or_a_method_overlordd_lacks_too() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    for (method, path) in [
        (Method::POST, "/api/nope"),
        (Method::DELETE, "/api/tickets"),
    ] {
        let res = s
            .raw(method, path, &[("cookie", &login.cookie())], Some("{}"))
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{path}: {}", res.text);
    }
}

#[tokio::test]
async fn a_session_mutation_with_origin_but_a_wrong_csrf_is_403_too() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    let res = s
        .raw(
            Method::POST,
            "/api/sessions/w1/abort",
            &[
                ("cookie", &login.cookie()),
                ("origin", ORIGIN),
                ("x-overlord-csrf", "nope"),
            ],
            Some("{}"),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_session_mutation_with_origin_and_csrf_passes_audited_under_the_passkeys_subject() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    let res = s
        .raw(
            Method::POST,
            "/api/sessions/w1/abort",
            &[
                ("cookie", &login.cookie()),
                ("origin", ORIGIN),
                ("x-overlord-csrf", &login.csrf),
            ],
            Some("{}"),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let row = &audit_rows(&s.db)[0];
    assert_eq!(row.0.as_deref(), Some("web:user"));
    assert_eq!(row.3, "ok");
}

#[tokio::test]
async fn a_session_past_half_life_gets_its_rotated_cookie_on_an_api_call() {
    let s = serve();
    let (_, login) = s.signed_in().await;
    s.advance(SESSION_SECONDS / 2.0 + 1.0);
    let res = s.get(&tickets(), &[("cookie", &login.cookie())]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(
        res.headers
            .get_all("set-cookie")
            .iter()
            .any(|c| c.to_str().unwrap().starts_with("overlord_sid="))
    );
}

#[tokio::test]
async fn no_bearer_and_no_session_is_401() {
    let s = serve();
    assert_eq!(
        s.get(&tickets(), &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let forged = s
        .get(&tickets(), &[("cookie", "overlord_sid=made-up")])
        .await;
    assert_eq!(forged.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bearer_mutations_need_neither_origin_nor_csrf_and_are_audited_as_api() {
    let s = serve();
    let bearer = format!("Bearer {TOKEN}");
    let res = s
        .raw(
            Method::POST,
            "/api/sessions/w1/abort",
            &[("authorization", &bearer)],
            Some("{}"),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let row = &audit_rows(&s.db)[0];
    assert_eq!(row.0.as_deref(), Some("api"));
    assert_eq!(row.3, "ok");
}

#[tokio::test]
async fn cors_answers_a_listed_origin_with_credentials_and_ignores_others() {
    let s = serve();
    let pre = s
        .raw(
            Method::OPTIONS,
            "/api/tickets",
            &[("access-control-request-method", "GET"), ("origin", ORIGIN)],
            None,
        )
        .await;
    assert_eq!(pre.header("access-control-allow-origin"), Some(ORIGIN));
    assert_eq!(pre.header("access-control-allow-credentials"), Some("true"));
    let evil = s
        .raw(
            Method::OPTIONS,
            "/api/tickets",
            &[("origin", "https://evil.test")],
            None,
        )
        .await;
    assert_eq!(evil.header("access-control-allow-origin"), None);
}

#[tokio::test]
async fn the_old_page_routes_are_gone() {
    let s = serve();
    assert_eq!(s.get("/login", &[]).await.status, StatusCode::NOT_FOUND);
    assert_eq!(s.get("/auth/me", &[]).await.status, StatusCode::NOT_FOUND);
}
