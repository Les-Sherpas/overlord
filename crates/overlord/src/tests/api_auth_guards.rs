//! The guards of `/api/auth` that the sign-in does not reach: the buckets a browser mutation spends, the 503 of an
//! unreadable store on every route, and a session-less request.

use axum::http::StatusCode;
use serde_json::json;

use crate::tests::auth_support::Server;

fn session_headers<'a>(cookie: &'a str, csrf: &'a str) -> [(&'a str, &'a str); 2] {
    [("cookie", cookie), ("x-overlord-csrf", csrf)]
}

#[tokio::test]
async fn one_address_that_mutates_without_a_session_is_stopped_after_its_sixty_actions() {
    let s = Server::new(None);
    s.signed_in().await;
    let mut statuses = Vec::new();
    for _ in 0..61 {
        statuses.push(s.post("/api/auth/logout", &json!({}), &[]).await);
    }
    assert!(
        statuses[..60]
            .iter()
            .all(|a| a.status == StatusCode::UNAUTHORIZED)
    );
    let spent = &statuses[60];
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many actions from this address");
}

#[tokio::test]
async fn one_session_acting_from_many_addresses_is_stopped_after_its_sixty_actions() {
    let s = Server::new(Some("127.0.0.1"));
    let login = s.signed_in().await;
    let cookie = login.cookie();
    let mut last = None;
    for n in 0..61 {
        let ip = format!("198.51.100.{n}");
        let mut headers = session_headers(&cookie, &login.csrf).to_vec();
        headers.push(("x-forwarded-for", &ip));
        let answer = s.post("/api/nope", &json!({}), &headers).await;
        if n < 60 {
            assert_ne!(
                answer.status,
                StatusCode::TOO_MANY_REQUESTS,
                "{n}: {}",
                answer.text
            );
        }
        last = Some(answer);
    }
    let spent = last.unwrap();
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many actions in this session");
}

#[tokio::test]
async fn every_route_answers_503_when_the_session_store_cannot_be_read() {
    let s = Server::new(None);
    s.db.conn().execute("DROP TABLE web_sessions", []).unwrap();
    let answers = [
        s.post("/api/auth/register/options", &json, &[]).await,
        s.post("/api/auth/register", &json, &[]).await,
        s.post("/api/auth/login", &json, &[]).await,
        s.post("/api/auth/passkeys", &json, &[]).await,
        s.get("/api/auth/passkeys", &[]).await,
        s.get("/api/auth/enrollment", &[]).await,
    ];
    for answer in answers {
        assert_eq!(
            answer.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{}",
            answer.text
        );
        assert_eq!(answer.error(), "the session store is unreadable");
    }
}

#[tokio::test]
async fn a_request_without_a_session_is_401_on_me_and_logout() {
    let s = Server::new(None);
    s.signed_in().await;
    assert_eq!(
        s.post("/api/auth/logout", &json!({}), &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let me = s.get("/api/auth/me", &[]).await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    assert_eq!(me.error(), "no session");
}
