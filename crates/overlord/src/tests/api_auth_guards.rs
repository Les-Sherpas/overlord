//! The guards of `/api/auth` that the ceremonies do not reach: the buckets a browser mutation spends, the 503 of an
//! unreadable store on every route, a session-less mutation, and the transaction that refuses a second first passkey
//! or an id already taken. Every refusal leaves the passkeys as they were.

use axum::http::StatusCode;
use rusqlite::types::Value as Sql;
use serde_json::json;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;

use crate::tests::api_support::{ENROLL, ORIGIN, audit_rows};
use crate::tests::auth_support::{Server, soft_registration};

fn session_headers<'a>(cookie: &'a str, csrf: &'a str) -> [(&'a str, &'a str); 2] {
    [("cookie", cookie), ("x-overlord-csrf", csrf)]
}

fn passkey_ids(s: &Server) -> Vec<String> {
    let mut stmt =
        s.db.conn()
            .prepare("SELECT id FROM web_passkeys ORDER BY id")
            .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The row of the one passkey `s` holds: its subject and its stored credential.
fn the_row(s: &Server) -> (String, Sql) {
    s.db.conn()
        .query_row("SELECT subject, passkey FROM web_passkeys", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
}

fn copy_row(s: &Server, id: &str, (subject, passkey): &(String, Sql)) {
    s.db.conn()
        .execute(
            "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) VALUES (?1, ?2, ?3, 0, 0)",
            rusqlite::params![id, subject, passkey],
        )
        .unwrap();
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
    let (_, login) = s.signed_in().await;
    let cookie = login.cookie();
    let mut last = None;
    for n in 0..61 {
        let ip = format!("198.51.100.{n}");
        let mut headers = session_headers(&cookie, &login.csrf).to_vec();
        headers.push(("x-forwarded-for", &ip));
        let answer = s
            .post("/api/auth/register/options", &json!({}), &headers)
            .await;
        if n < 60 {
            assert_eq!(answer.status, StatusCode::OK, "{n}: {}", answer.text);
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
    let json = json!({});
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
        assert_eq!(answer.error(), "the session or passkey store is unreadable");
    }
}

#[tokio::test]
async fn an_enrolled_overlord_asks_for_a_session_before_it_takes_a_registration_or_a_revocation() {
    let s = Server::new(None);
    s.signed_in().await;
    for (path, body) in [
        ("/api/auth/register", json!({})),
        ("/api/auth/passkeys", json!({ "id": "x" })),
    ] {
        let answer = s.post(path, &body, &[]).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer.error(), "no session");
    }
    for path in ["/api/auth/passkeys", "/api/auth/me"] {
        let answer = s.get(path, &[]).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer.error(), "no session");
    }
    assert_eq!(passkey_ids(&s).len(), 1);
}

#[tokio::test]
async fn a_first_enrollment_that_finds_a_passkey_already_stored_is_refused_and_stores_nothing() {
    let elsewhere = Server::new(None);
    elsewhere.signed_in().await;
    let row = the_row(&elsewhere);

    let s = Server::new(None);
    let enroll = [("x-overlord-enroll", ENROLL)];
    let mut soft = SoftPasskey::new(true);
    let options = s.options("/api/auth/register/options", &enroll).await;
    // A concurrent enrollment landed its passkey between the options and this answer.
    copy_row(&s, "landed-first", &row);
    let answer = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, ORIGIN),
            &enroll,
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN, "{}", answer.text);
    assert_eq!(answer.error(), "a passkey already exists");
    assert_eq!(passkey_ids(&s), ["landed-first"]);
    let audit = audit_rows(&s.db);
    let refused = audit.iter().find(|r| r.3 == "refused").unwrap();
    assert_eq!(
        (refused.1.as_str(), refused.3.as_str()),
        ("auth.register", "refused")
    );
    let enrolment = s.get("/api/auth/enrollment", &[]).await;
    assert_eq!(enrolment.json(), json!({ "open": true }));
}

#[tokio::test]
async fn a_credential_id_taken_between_the_options_and_the_answer_is_refused_with_the_session_kept()
{
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let cookie = login.cookie();
    let headers = session_headers(&cookie, &login.csrf);
    let options = s.options("/api/auth/register/options", &headers).await;
    let mut second = SoftPasskey::new(true);
    let answer = soft_registration(&mut second, &options, ORIGIN);
    let id = answer["credential"]["id"].as_str().unwrap().to_owned();
    copy_row(&s, &id, &the_row(&s));
    let refused = s.post("/api/auth/register", &answer, &headers).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    assert_eq!(refused.error(), "that credential id is already registered");
    assert_eq!(passkey_ids(&s).len(), 2);
    let audit = audit_rows(&s.db);
    let last = audit.iter().find(|r| r.3 == "refused").unwrap();
    assert_eq!(
        (last.1.as_str(), last.2.as_deref(), last.3.as_str()),
        ("auth.register", Some(id.as_str()), "refused")
    );
    // The session still stands.
    assert_eq!(
        s.get("/api/auth/me", &[("cookie", &cookie)]).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn revoking_a_credential_that_is_not_stored_is_a_404_and_an_audited_refusal() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let row = the_row(&s);
    copy_row(&s, "spare", &row);
    let cookie = login.cookie();
    let answer = s
        .post(
            "/api/auth/passkeys",
            &json!({ "id": "ghost" }),
            &session_headers(&cookie, &login.csrf),
        )
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(answer.error(), "no such credential");
    assert_eq!(passkey_ids(&s).len(), 2);
    let audit = audit_rows(&s.db);
    let last = audit.iter().find(|r| r.3 == "refused").unwrap();
    assert_eq!(
        (last.1.as_str(), last.2.as_deref(), last.3.as_str()),
        ("auth.passkey.revoke", Some("ghost"), "refused")
    );
}
