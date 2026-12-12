//! The web app's auth under `/api/auth`, driven by software authenticators: no browser, real P-256, real CBOR, the
//! ceremonies verified by webauthn-rs.

use crate::tests::api_support;
use crate::tests::auth_support;

use crate::api::WebGuards;
use crate::api::auth::enrolled::{enrolled_before, mark_enrolled};
use crate::api::auth::limits::Limiter;
use crate::api::auth::passkey::subject_user_handle;
use crate::api::auth::sessions::{
    ABSOLUTE_SECONDS, SESSION_SECONDS, create_session, csrf_ok, live_session, revoke_all,
    session_count, session_for,
};
use crate::api::web::{Enroll, web_deps};
use crate::config::daemon::DaemonFile;
use api_support::{ENROLL, KEY, ORIGIN, SUBJECT, T0, TOKEN, audit_rows};
use auth_support::{
    Server, assertion, assertion_at, authenticator, b64url, registration, registration_flagged,
    sid_of, soft_assertion, soft_registration,
};
use axum::http::{Method, StatusCode};
use overlord_core::state::{StateDir, api_port};
use serde_json::json;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;

const PROJECT: &str = "%2Ftest%2Fworkspace";

fn session_headers<'a>(cookie: &'a str, csrf: &'a str) -> [(&'a str, &'a str); 2] {
    [("cookie", cookie), ("x-overlord-csrf", csrf)]
}

// --- the door ---

#[tokio::test]
async fn refuses_registration_without_the_enrollment_token_then_accepts_the_first_passkey_with_it()
{
    let s = Server::new(None);
    let bare = s.post("/api/auth/register/options", &json!({}), &[]).await;
    assert_eq!(bare.status, StatusCode::FORBIDDEN);
    let wrong = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &[("x-overlord-enroll", "wrong")],
        )
        .await;
    assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    assert_eq!(wrong.error(), "the enrollment token is missing or wrong");
    let asked = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &[("x-overlord-enroll", ENROLL)],
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK);
    assert_eq!(asked.header("cache-control"), Some("no-store"));
    let options = asked.json();
    assert_ne!(options["challenge"].as_str().unwrap(), "");
    let keys: Vec<&str> = options
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "rp",
            "user",
            "challenge",
            "pubKeyCredParams",
            "timeout",
            "excludeCredentials",
            "authenticatorSelection",
            "attestation",
            "extensions"
        ]
    );
    assert_eq!(
        options["rp"],
        json!({ "id": "workspace.test", "name": "overlord" })
    );
    assert_eq!(
        (&options["user"]["name"], &options["user"]["displayName"]),
        (&json!("user"), &json!("user"))
    );
    assert_eq!(options["timeout"], json!(300_000));
    assert_eq!(
        options["authenticatorSelection"]["userVerification"],
        "required"
    );
    // A discoverable passkey when the authenticator can make one: the sign-in page's autofill lists only those.
    assert_eq!(
        options["authenticatorSelection"]["residentKey"],
        "preferred"
    );
    assert_eq!(options["excludeCredentials"], json!([]));
    // Compact JSON and a newline, as `JSON.stringify` writes it.
    assert!(asked.text.ends_with("}\n") && !asked.text.contains("\n  "));
    let mut soft = SoftPasskey::new(true);
    let enrolled = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, ORIGIN),
            &[("x-overlord-enroll", ENROLL)],
        )
        .await;
    assert_eq!(enrolled.status, StatusCode::OK, "{}", enrolled.text);
}

#[tokio::test]
async fn a_software_passkey_registers_then_logs_in_twice_its_counter_kept() {
    let s = Server::new(None);
    let mut soft = SoftPasskey::new(true);
    let id = s.soft_register(&mut soft).await;
    let first = s.soft_login(&mut soft).await;
    let second = s.soft_login(&mut soft).await;
    assert_ne!(first.sid, second.sid);
    let (row, count): (String, i64) =
        s.db.conn()
            .query_row("SELECT id, sign_count FROM web_passkeys", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
    assert_eq!((row.as_str(), count), (id.as_str(), 2));
    let logins: Vec<(Option<String>, String)> = audit_rows(&s.db)
        .into_iter()
        .filter(|r| r.1 == "auth.login")
        .map(|r| (r.2, r.3))
        .collect();
    assert_eq!(logins, vec![(Some(id.clone()), "ok".to_owned()); 2]);
    // The login options name the one passkey, with the user verification the ceremony then requires.
    let options = s.options("/api/auth/login/options", &[]).await;
    assert_eq!(options["allowCredentials"][0]["id"], json!(id));
    assert_eq!(options["rpId"], "workspace.test");
    assert_eq!(options["userVerification"], "required");
}

#[tokio::test]
async fn a_registered_passkey_logs_in_and_yields_a_session_logout_needs_csrf() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let cookie = login.cookie();
    let me = s.get("/api/auth/me", &[("cookie", &cookie)]).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.json()["subject"], SUBJECT);
    assert_eq!(me.json()["csrf"], login.csrf.as_str());
    let bad = s
        .post(
            "/api/auth/logout",
            &json!({}),
            &session_headers(&cookie, "nope"),
        )
        .await;
    assert_eq!(bad.status, StatusCode::FORBIDDEN);
    assert_eq!(bad.error(), "missing or wrong x-overlord-csrf");
    let out = s
        .post(
            "/api/auth/logout",
            &json!({}),
            &session_headers(&cookie, &login.csrf),
        )
        .await;
    assert_eq!(out.status, StatusCode::OK);
    assert_eq!(out.json(), json!({ "ok": true }));
    let cleared: Vec<&str> = out
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        cleared,
        [
            "overlord_sid=; Path=/; Max-Age=0; SameSite=Strict; HttpOnly",
            "overlord_csrf=; Path=/; Max-Age=0; SameSite=Strict"
        ]
    );
    let after = s.get("/api/auth/me", &[("cookie", &cookie)]).await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    assert_eq!(after.error(), "no session");
    let rows = audit_rows(&s.db);
    assert_eq!(rows[0].1, "auth.logout");
    assert_eq!(rows[0].0.as_deref(), Some(SUBJECT));
    assert_eq!(rows[0].3, "ok");
}

/// Some passkey providers write no `clientExtensionResults`: the contract leaves it optional, and both ceremonies pass.
#[tokio::test]
async fn a_credential_with_no_client_extension_results_registers_and_logs_in() {
    let s = Server::new(None);
    let mut auth = authenticator();
    let enroll = [("x-overlord-enroll", ENROLL)];
    let challenge = s.challenge("/api/auth/register/options", &enroll).await;
    let mut body = registration(&auth, &challenge);
    body["credential"]
        .as_object_mut()
        .unwrap()
        .remove("clientExtensionResults");
    let registered = s.post("/api/auth/register", &body, &enroll).await;
    assert_eq!(registered.status, StatusCode::OK, "{}", registered.text);
    let challenge = s.challenge("/api/auth/login/options", &[]).await;
    let mut body = assertion(&mut auth, &challenge);
    body["credential"]
        .as_object_mut()
        .unwrap()
        .remove("clientExtensionResults");
    let login = s.post("/api/auth/login", &body, &[]).await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.text);
    let spec = s.get("/api/openapi.json", &[]).await.json();
    for schema in ["RegistrationResponse", "AuthenticationResponse"] {
        let required = &spec["components"]["schemas"][schema]["required"];
        assert!(
            !required
                .as_array()
                .unwrap()
                .contains(&json!("clientExtensionResults")),
            "{schema} requires clientExtensionResults: {required}"
        );
    }
}

#[tokio::test]
async fn a_mutation_from_another_origin_or_with_no_csrf_is_refused() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let cookie = login.cookie();
    let wrong_origin = s
        .raw(
            Method::POST,
            "/api/auth/logout",
            &[
                ("cookie", &cookie),
                ("origin", "https://evil.test"),
                ("x-overlord-csrf", &login.csrf),
            ],
            None,
        )
        .await;
    assert_eq!(wrong_origin.status, StatusCode::FORBIDDEN);
    assert_eq!(wrong_origin.error(), "origin mismatch");
    let no_csrf = s
        .post("/api/auth/logout", &json!({}), &[("cookie", &cookie)])
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_session_mutation_passes_from_every_listed_origin_the_vite_dev_server_included() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let vite = s
        .raw(
            Method::POST,
            "/api/auth/logout",
            &[
                ("cookie", &login.cookie()),
                ("origin", "http://localhost:5173"),
                ("x-overlord-csrf", &login.csrf),
            ],
            None,
        )
        .await;
    assert_eq!(vite.status, StatusCode::OK);
}

#[tokio::test]
async fn a_refusal_after_the_session_rotated_still_carries_the_rotated_cookie() {
    let s = Server::new(None);
    let (mut soft, first) = s.signed_in().await;
    let second = s.soft_login(&mut soft).await;
    s.advance(7.0 * 60.0 * 60.0); // past half the 12 h life: the next use rotates the id
    let bad_csrf = s
        .post(
            "/api/auth/logout",
            &json!({}),
            &session_headers(&first.cookie(), "nope"),
        )
        .await;
    assert_eq!(bad_csrf.status, StatusCode::FORBIDDEN);
    assert_ne!(sid_of(&bad_csrf), "");
    let stale = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &session_headers(&second.cookie(), &second.csrf),
        )
        .await;
    assert_eq!(stale.status, StatusCode::FORBIDDEN);
    assert_eq!(stale.error(), "log in again before adding a passkey");
    assert_ne!(sid_of(&stale), "");
}

const SPENT: &str = "the challenge is not one this server minted, or it expired";

#[tokio::test]
async fn a_replayed_login_or_registration_is_refused_its_challenge_spent() {
    let s = Server::new(None);
    let mut soft = SoftPasskey::new(true);
    let enroll = [("x-overlord-enroll", ENROLL)];
    // A refused answer spends its challenge too: the honest answer to the same options comes too late.
    let options = s.options("/api/auth/register/options", &enroll).await;
    let refused = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, "https://evil.test"),
            &enroll,
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let honest = soft_registration(&mut soft, &options, ORIGIN);
    let again = s.post("/api/auth/register", &honest, &enroll).await;
    assert_eq!(again.status, StatusCode::FORBIDDEN);
    assert_eq!(again.error(), SPENT);
    s.soft_register(&mut soft).await;
    let options = s.options("/api/auth/login/options", &[]).await;
    let asserted = soft_assertion(&mut soft, &options, ORIGIN);
    assert_eq!(
        s.post("/api/auth/login", &asserted, &[]).await.status,
        StatusCode::OK
    );
    let replay = s.post("/api/auth/login", &asserted, &[]).await;
    assert_eq!(replay.status, StatusCode::FORBIDDEN);
    assert_eq!(replay.error(), SPENT);
    // The same assertion under a challenge minted since: its client data signed the old one.
    let mut moved = asserted.clone();
    moved["challenge"] = json!(s.challenge("/api/auth/login/options", &[]).await);
    let answer = s.post("/api/auth/login", &moved, &[]).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN, "{}", answer.text);
    assert!(
        answer.error().starts_with("the passkey did not verify:"),
        "{}",
        answer.error()
    );
    let logins: Vec<String> = audit_rows(&s.db)
        .into_iter()
        .filter(|r| r.1 == "auth.login")
        .map(|r| r.3)
        .collect();
    assert_eq!(logins, ["refused", "ok"]);
}

#[tokio::test]
async fn an_answer_from_another_origin_or_rp_id_is_refused_whatever_origin_header_carried_it() {
    let s = Server::new(None);
    let enroll = [("x-overlord-enroll", ENROLL)];
    for origin in [
        "https://workspace.test",
        "http://workspace.test:8080",
        "http://evil.test",
        "http://sub.workspace.test",
    ] {
        let mut soft = SoftPasskey::new(true);
        let options = s.options("/api/auth/register/options", &enroll).await;
        let answer = s
            .post(
                "/api/auth/register",
                &soft_registration(&mut soft, &options, origin),
                &enroll,
            )
            .await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{origin}");
        assert_eq!(
            answer.error(),
            "the passkey did not verify: The clients relying party origin does not match our servers information"
        );
    }
    // The right origin, but an authenticator that signed for another RP ID.
    let mut soft = SoftPasskey::new(true);
    let mut options = s.options("/api/auth/register/options", &enroll).await;
    options["rp"]["id"] = json!("evil.test");
    let answer = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, ORIGIN),
            &enroll,
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: The clients relying party id hash does not match the hash of our relying party id"
    );
    s.soft_register(&mut soft).await;
    let options = s.options("/api/auth/login/options", &[]).await;
    let answer = s
        .post(
            "/api/auth/login",
            &soft_assertion(&mut soft, &options, "https://evil.test"),
            &[],
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: The clients relying party origin does not match our servers information"
    );
    assert_eq!(audit_rows(&s.db)[0].3, "refused");
}

#[tokio::test]
async fn a_challenge_is_void_after_five_minutes_in_either_ceremony() {
    let s = Server::new(None);
    let mut soft = SoftPasskey::new(true);
    let enroll = [("x-overlord-enroll", ENROLL)];
    let options = s.options("/api/auth/register/options", &enroll).await;
    s.advance(5.0 * 60.0 + 1.0);
    let late = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, ORIGIN),
            &enroll,
        )
        .await;
    assert_eq!(late.status, StatusCode::FORBIDDEN);
    assert_eq!(late.error(), SPENT);
    s.soft_register(&mut soft).await;
    let options = s.options("/api/auth/login/options", &[]).await;
    s.advance(5.0 * 60.0 + 1.0);
    let late = s
        .post(
            "/api/auth/login",
            &soft_assertion(&mut soft, &options, ORIGIN),
            &[],
        )
        .await;
    assert_eq!(late.status, StatusCode::FORBIDDEN);
    assert_eq!(late.error(), SPENT);
    // Just inside the five minutes, the same ceremony passes.
    let options = s.options("/api/auth/login/options", &[]).await;
    s.advance(5.0 * 60.0 - 1.0);
    let body = soft_assertion(&mut soft, &options, ORIGIN);
    assert_eq!(
        s.post("/api/auth/login", &body, &[]).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_wrong_signature_is_refused_and_the_audit_keeps_the_row() {
    let s = Server::new(None);
    let mut auth = authenticator();
    s.register(&auth).await;
    let challenge = s.challenge("/api/auth/login/options", &[]).await;
    let mut forged = assertion(&mut auth, &challenge);
    let other = assertion(&mut authenticator(), &challenge);
    forged["credential"]["response"]["signature"] =
        other["credential"]["response"]["signature"].clone();
    let answer = s.post("/api/auth/login", &forged, &[]).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: Authentication has failed"
    );
    let rows = audit_rows(&s.db);
    assert!(rows.iter().any(|r| r.1 == "auth.login" && r.3 == "refused"));
    assert!(rows.iter().any(|r| r.1 == "auth.register" && r.3 == "ok"));
}

#[tokio::test]
async fn a_login_with_no_minted_challenge_adds_no_audit_row_an_unknown_credential_with_one_adds_one()
 {
    let s = Server::new(None);
    let mut auth = authenticator();
    let unknown_id = b64url(b"no-such-key");
    let mut stranger = assertion(&mut auth, "made-up");
    stranger["credential"]["rawId"] = json!(unknown_id);
    let refused = s.post("/api/auth/login", &stranger, &[]).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(
        refused.error(),
        "the challenge is not one this server minted, or it expired"
    );
    let logins = |s: &Server| -> Vec<String> {
        audit_rows(&s.db)
            .into_iter()
            .filter(|r| r.1 == "auth.login")
            .map(|r| r.3)
            .collect()
    };
    assert_eq!(logins(&s), Vec::<String>::new());
    s.register(&auth).await;
    let challenge = s.challenge("/api/auth/login/options", &[]).await;
    let mut unknown = assertion(&mut auth, &challenge);
    unknown["credential"]["rawId"] = json!(unknown_id);
    let answer = s.post("/api/auth/login", &unknown, &[]).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(answer.error(), "unknown credential");
    assert_eq!(logins(&s), ["refused"]);
    assert_eq!(audit_rows(&s.db)[0].2.as_deref(), Some(unknown_id.as_str()));
}

#[tokio::test]
async fn a_sign_count_that_does_not_advance_is_refused_the_credential_reads_as_cloned() {
    let s = Server::new(None);
    let mut auth = authenticator();
    s.register(&auth).await;
    // Options minted before the first login hold the count as it then stood (0); the row has moved on since.
    let stale = s.challenge("/api/auth/login/options", &[]).await;
    let first = s.challenge("/api/auth/login/options", &[]).await;
    let ok = s
        .post("/api/auth/login", &assertion(&mut auth, &first), &[])
        .await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text);
    let clone = s
        .post(
            "/api/auth/login",
            &assertion_at(&mut auth, &stale, 1, 0x05),
            &[],
        )
        .await;
    assert_eq!(clone.status, StatusCode::FORBIDDEN);
    assert_eq!(
        clone.error(),
        "sign count went from 1 to 1: the credential may be cloned"
    );
    // Options minted after it hold the count of 1 themselves.
    let fresh = s.challenge("/api/auth/login/options", &[]).await;
    let again = s
        .post(
            "/api/auth/login",
            &assertion_at(&mut auth, &fresh, 1, 0x05),
            &[],
        )
        .await;
    assert_eq!(again.status, StatusCode::FORBIDDEN);
    assert!(
        again.error().starts_with("the passkey did not verify:"),
        "{}",
        again.error()
    );
    let count: i64 =
        s.db.conn()
            .query_row("SELECT sign_count FROM web_passkeys", [], |r| r.get(0))
            .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn login_attempts_are_rate_limited_per_address() {
    let s = Server::new(None);
    s.register(&authenticator()).await;
    let mut statuses = Vec::new();
    for _ in 0..6 {
        let answer = s
            .post(
                "/api/auth/login/options",
                &json!({}),
                &[("x-forwarded-for", "10.0.0.9")],
            )
            .await;
        statuses.push(answer.status.as_u16());
    }
    assert_eq!(statuses, [200, 200, 200, 200, 200, 429]);
}

#[tokio::test]
async fn login_answers_are_rate_limited_per_address() {
    let s = Server::new(Some("127.0.0.1"));
    s.register(&authenticator()).await;
    let login = |ip: &'static str| {
        let s = &s;
        async move {
            s.post("/api/auth/login", &json!({}), &[("x-forwarded-for", ip)])
                .await
        }
    };
    for _ in 0..10 {
        assert_eq!(login("203.0.113.9").await.status, StatusCode::BAD_REQUEST);
    }
    let spent = login("203.0.113.9").await;
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many attempts from this address");
    let other = login("203.0.113.10").await;
    assert_eq!(other.status, StatusCode::BAD_REQUEST);
    assert_eq!(other.error(), "the body is not an assertion response");
}

#[tokio::test]
async fn the_service_wide_login_bucket_stops_a_spread_of_addresses() {
    let s = Server::new(Some("127.0.0.1"));
    s.register(&authenticator()).await;
    for n in 0..120 {
        let ip = format!("198.51.100.{n}");
        let answer = s
            .post(
                "/api/auth/login/options",
                &json!({}),
                &[("x-forwarded-for", &ip)],
            )
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{ip}: {}", answer.text);
    }
    let spent = s
        .post(
            "/api/auth/login/options",
            &json!({}),
            &[("x-forwarded-for", "198.51.100.200")],
        )
        .await;
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many logins in flight");
}

#[tokio::test]
async fn an_unreadable_store_answers_503() {
    let s = Server::new(None);
    s.db.conn().execute("DROP TABLE web_sessions", []).unwrap();
    let me = s.get("/api/auth/me", &[]).await;
    assert_eq!(me.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(me.error(), "the session or passkey store is unreadable");
    let options = s.post("/api/auth/login/options", &json!({}), &[]).await;
    assert_eq!(options.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn a_duplicate_credential_id_is_refused_a_session_may_not_replace_the_key_behind_an_id() {
    let s = Server::new(None);
    let mut auth = authenticator();
    s.register(&auth).await;
    let login = s.login(&mut auth).await;
    let cookie = login.cookie();
    let headers = session_headers(&cookie, &login.csrf);
    let options = s.options("/api/auth/register/options", &headers).await;
    assert_eq!(
        options["excludeCredentials"],
        json!([{ "type": "public-key", "id": b64url(&auth.credential_id) }])
    );
    // The *first* credential's id again, under a new key: the takeover the exclusion refuses (webauthn-rs 0.6.2 words
    // an excluded credential as an altered algorithm).
    let mut other = authenticator();
    other.credential_id.clone_from(&auth.credential_id);
    let challenge = options["challenge"].as_str().unwrap();
    let answer = s
        .post(
            "/api/auth/register",
            &registration(&other, challenge),
            &headers,
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: A credential alg that was not allowed in the request was attempted."
    );
    let row = &audit_rows(&s.db)[0];
    assert_eq!(
        (row.1.as_str(), row.2.as_deref(), row.3.as_str()),
        ("auth.register", Some("register"), "refused")
    );
}

#[tokio::test]
async fn adding_a_passkey_needs_the_csrf_header_and_a_login_newer_than_five_minutes() {
    let s = Server::new(None);
    let mut auth = authenticator();
    s.register(&auth).await;
    let login = s.login(&mut auth).await;
    let cookie = login.cookie();
    // No CSRF token on the mutation.
    let no_csrf = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &[("cookie", &cookie)],
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);
    // Six minutes on: the session is live and its CSRF right, but the login is past the five-minute freshness.
    s.advance(6.0 * 60.0);
    let stale = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &session_headers(&cookie, &login.csrf),
        )
        .await;
    assert_eq!(stale.status, StatusCode::FORBIDDEN);
    assert_eq!(stale.error(), "log in again before adding a passkey");
}

const SPARE: &str = "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) SELECT 'spare', subject, passkey, 0, created_ts FROM web_passkeys";

#[tokio::test]
async fn revoking_a_passkey_needs_a_login_newer_than_five_minutes() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    s.db.conn().execute(SPARE, []).unwrap();
    s.advance(6.0 * 60.0);
    let stale = s
        .post(
            "/api/auth/passkeys",
            &json!({ "id": "spare" }),
            &session_headers(&login.cookie(), &login.csrf),
        )
        .await;
    assert_eq!(stale.status, StatusCode::FORBIDDEN);
    assert_eq!(stale.error(), "log in again before revoking a passkey");
}

#[tokio::test]
async fn revoking_a_passkey_needs_its_id() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    s.db.conn().execute(SPARE, []).unwrap();
    let nameless = s
        .post(
            "/api/auth/passkeys",
            &json!({ "credential": "spare" }),
            &session_headers(&login.cookie(), &login.csrf),
        )
        .await;
    assert_eq!(nameless.status, StatusCode::BAD_REQUEST);
    assert_eq!(nameless.error(), "the body names no credential");
}

#[tokio::test]
async fn the_first_passkey_removes_the_enrollment_password_file() {
    let mut file = None;
    let s = Server::with(None, |f, deps| {
        let dir = StateDir::at(f.world.state_dir());
        std::fs::write(dir.web_enroll_token_file(), ENROLL).unwrap();
        file = Some(dir.web_enroll_token_file());
        deps.web.as_mut().unwrap().enroll =
            std::sync::Arc::new(Enroll::new(Some(ENROLL.to_owned()), Some(dir)));
    });
    let file = file.unwrap();
    assert!(file.exists());
    s.register(&authenticator()).await;
    assert!(
        !file.exists(),
        "the launcher would reopen the enrollment page"
    );
}

#[tokio::test]
async fn a_rotated_session_survives_the_grace_id_and_the_cookie_both_answer_me() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    s.advance(7.0 * 60.0 * 60.0); // past half the 12 h life: the next use rotates the id
    let first = s.get("/api/auth/me", &[("cookie", &login.cookie())]).await;
    assert_eq!(first.status, StatusCode::OK);
    let rotated = sid_of(&first);
    assert_ne!(rotated, "");
    let again = s
        .get(
            "/api/auth/me",
            &[("cookie", &format!("overlord_sid={rotated}"))],
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    // And the old id still answers inside its grace, so a request already in flight is not logged out.
    let during = s.get("/api/auth/me", &[("cookie", &login.cookie())]).await;
    assert_eq!(during.status, StatusCode::OK);
}

#[tokio::test]
async fn a_login_whose_authenticator_did_not_verify_the_user_is_refused() {
    let s = Server::new(None);
    let mut auth = authenticator();
    s.register(&auth).await;
    let challenge = s.challenge("/api/auth/login/options", &[]).await;
    // UP only: a security key found without its PIN is not this door's key.
    let next = auth.sign_count + 1;
    let answer = s
        .post(
            "/api/auth/login",
            &assertion_at(&mut auth, &challenge, next, 0x01),
            &[],
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: The user verified bit is not set, and required by policy"
    );
    // Nor is a registration whose authenticator did not verify the user.
    let s = Server::new(None);
    let enroll = [("x-overlord-enroll", ENROLL)];
    let challenge = s.challenge("/api/auth/register/options", &enroll).await;
    let answer = s
        .post(
            "/api/auth/register",
            &registration_flagged(&authenticator(), &challenge, 0x41),
            &enroll,
        )
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer.error(),
        "the passkey did not verify: The user verified bit is not set, and required by policy"
    );
}

#[tokio::test]
async fn an_oversized_body_is_refused_before_it_is_parsed() {
    let s = Server::new(None);
    let body = "x".repeat(70 * 1024);
    let answer = s
        .raw(
            Method::POST,
            "/api/auth/login",
            &[("content-type", "application/json"), ("origin", ORIGIN)],
            Some(&body),
        )
        .await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn one_address_that_exhausts_its_logins_leaves_the_others_alone_and_the_proxy_hop_is_believed()
 {
    let s = Server::new(Some("127.0.0.1"));
    s.register(&authenticator()).await;
    let spoof = |ip: &'static str| {
        let s = &s;
        async move {
            s.post(
                "/api/auth/login/options",
                &json!({}),
                &[("x-forwarded-for", ip)],
            )
            .await
            .status
        }
    };
    for _ in 0..5 {
        assert_eq!(spoof("203.0.113.9").await, StatusCode::OK);
    }
    assert_eq!(spoof("203.0.113.9").await, StatusCode::TOO_MANY_REQUESTS);
    // A second client behind the same proxy is not locked out by the first one's spending.
    assert_eq!(spoof("203.0.113.10").await, StatusCode::OK);
}

#[tokio::test]
async fn the_last_passkey_cannot_be_revoked_and_a_retired_enrolment_never_re_arms() {
    let s = Server::new(None);
    let (_, login) = s.signed_in().await;
    let refused = s
        .post(
            "/api/auth/passkeys",
            &json!({ "id": "irrelevant" }),
            &session_headers(&login.cookie(), &login.csrf),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(
        refused.error(),
        "the last passkey is the door: add another before revoking this one"
    );
    // The enrolment token is retired in memory, and the flag outlives the rows: with every passkey gone, a token is
    // still no door — the caller is asked for a session it cannot have.
    s.db.conn().execute("DELETE FROM web_passkeys", []).unwrap();
    let reopened = s
        .post(
            "/api/auth/register/options",
            &json!({}),
            &[("x-overlord-enroll", ENROLL)],
        )
        .await;
    assert_eq!(reopened.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn with_two_passkeys_one_revokes_and_the_one_left_is_then_the_door() {
    let s = Server::new(None);
    let mut soft = SoftPasskey::new(true);
    let last = s.soft_register(&mut soft).await;
    let login = s.soft_login(&mut soft).await;
    s.db.conn().execute(SPARE, []).unwrap();
    let cookie = login.cookie();
    let headers = session_headers(&cookie, &login.csrf);
    let listed = s.get("/api/auth/passkeys", &[("cookie", &cookie)]).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json().as_array().unwrap().len(), 2);
    assert_eq!(listed.json()[0]["createdTs"].as_f64(), Some(T0));
    assert!(listed.text.contains("\"createdTs\":1800000000,"));
    let gone = s
        .post("/api/auth/passkeys", &json!({ "id": "spare" }), &headers)
        .await;
    assert_eq!(gone.status, StatusCode::OK);
    assert_eq!(gone.json(), json!({ "ok": true }));
    let door = s
        .post("/api/auth/passkeys", &json!({ "id": last }), &headers)
        .await;
    assert_eq!(door.status, StatusCode::CONFLICT);
    let mut stmt = s.db.conn().prepare("SELECT id FROM web_passkeys").unwrap();
    let left: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(left, [last]);
    let row = &audit_rows(&s.db)[0];
    assert_eq!(
        (row.1.as_str(), row.2.as_deref(), row.3.as_str()),
        ("auth.passkey.revoke", Some("spare"), "ok")
    );
}

#[tokio::test]
async fn an_origin_mismatch_on_registration_is_refused_without_an_audit_row_to_grow() {
    let s = Server::new(None);
    let wrong = s
        .raw(
            Method::POST,
            "/api/auth/register/options",
            &[
                ("content-type", "application/json"),
                ("origin", "https://evil.test"),
                ("x-overlord-enroll", ENROLL),
            ],
            None,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    assert_eq!(audit_rows(&s.db).len(), 0);
}

#[tokio::test]
async fn the_json_api_still_answers_on_its_bearer_token_beside_the_web_app() {
    let s = Server::new(None);
    let path = format!("/api/tickets?project={PROJECT}");
    let bearer = format!("Bearer {TOKEN}");
    let answer = s.get(&path, &[("authorization", &bearer)]).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(s.get(&path, &[]).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_auth_routes_answer_404_when_the_web_app_is_off() {
    let f = api_support::Fixture::new();
    let app = api_support::app(f.deps());
    let me = api_support::send(
        &app,
        Method::GET,
        "/api/auth/me",
        &api_support::As::Nobody,
        None,
    )
    .await;
    assert_eq!(me.status, StatusCode::NOT_FOUND);
    assert_eq!(
        me.error(),
        "the web app is off: this overlordd serves the JSON API alone"
    );
}

#[tokio::test]
async fn a_malformed_body_is_named_after_the_guards() {
    let s = Server::new(None);
    let body = s
        .raw(
            Method::POST,
            "/api/auth/login",
            &[("origin", ORIGIN)],
            Some("{\"id\": \"\"}"),
        )
        .await;
    assert_eq!(body.status, StatusCode::BAD_REQUEST);
    assert_eq!(body.error(), "the body is not an assertion response");
    let enroll = s
        .raw(
            Method::POST,
            "/api/auth/register",
            &[("origin", ORIGIN), ("x-overlord-enroll", ENROLL)],
            Some("nope"),
        )
        .await;
    assert_eq!(enroll.status, StatusCode::BAD_REQUEST);
    assert_eq!(enroll.error(), "the body is not a registration response");
}

#[tokio::test]
async fn with_no_passkey_the_login_has_no_options_and_the_enrollment_reads_open() {
    let s = Server::new(None);
    let open = s.get("/api/auth/enrollment", &[]).await;
    assert_eq!(open.status, StatusCode::OK);
    assert_eq!(open.json(), json!({ "open": true }));
    let none = s.post("/api/auth/login/options", &json!({}), &[]).await;
    assert_eq!(none.status, StatusCode::CONFLICT);
    assert_eq!(none.error(), "no passkey is enrolled yet");
    s.signed_in().await;
    let closed = s.get("/api/auth/enrollment", &[]).await;
    assert_eq!(closed.json(), json!({ "open": false }));
}

// --- the buckets and the sessions, without a browser ---

#[test]
fn evicts_the_oldest_bucket_instead_of_growing_without_a_bound() {
    let buckets = Limiter::with_max_keys(1.0, 0.0, 2);
    for key in ["a", "b", "c"] {
        buckets.take(key, 1000.0);
    }
    assert_eq!(buckets.size(), 2);
}

#[test]
fn a_csrf_header_of_the_tokens_length_in_characters_but_not_in_bytes_is_refused_not_thrown() {
    let f = api_support::Fixture::new();
    let db = f.open_db();
    let (_, session) = create_session(&db, SUBJECT, 1000.0).unwrap();
    let wide = "é".repeat(session.csrf.chars().count());
    assert!(!csrf_ok(&session, Some(&wide)));
    assert!(csrf_ok(&session, Some(&session.csrf)));
}

#[test]
fn a_stream_follows_its_session_through_rotations_and_loses_it_at_logout_or_expiry() {
    let f = api_support::Fixture::new();
    let db = f.open_db();
    let (cookie, session) = create_session(&db, SUBJECT, 1000.0).unwrap();
    assert_eq!(
        live_session(&db, &session.id, 1000.0).unwrap(),
        Some(session.id.clone())
    );
    // Another request rotates the id; the stream that holds the old one finds the new one.
    let half = 1000.0 + SESSION_SECONDS / 2.0;
    let rotated = session_for(&db, &cookie, half).unwrap().unwrap().session.id;
    assert_ne!(rotated, session.id);
    assert_eq!(
        live_session(&db, &session.id, half + 120.0).unwrap(),
        Some(rotated.clone())
    );
    assert_eq!(
        live_session(&db, &rotated, 1000.0 + 2.0 * SESSION_SECONDS).unwrap(),
        None
    );
    revoke_all(&db, SUBJECT).unwrap();
    assert_eq!(live_session(&db, &rotated, half).unwrap(), None);
}

#[test]
fn a_session_unused_for_its_whole_life_is_gone_and_its_row_deleted() {
    let f = api_support::Fixture::new();
    let db = f.open_db();
    let (cookie, _) = create_session(&db, SUBJECT, 1000.0).unwrap();
    assert!(
        session_for(&db, &cookie, 1000.0 + SESSION_SECONDS - 1.0)
            .unwrap()
            .is_some()
    );
    let (cookie, _) = create_session(&db, SUBJECT, 1000.0).unwrap();
    assert_eq!(
        session_for(&db, &cookie, 1000.0 + SESSION_SECONDS).unwrap(),
        None
    );
    assert_eq!(
        session_count(&db).unwrap(),
        1,
        "only the other session is left"
    );
}

#[test]
fn a_session_used_all_along_still_ends_seven_days_after_its_login() {
    let f = api_support::Fixture::new();
    let db = f.open_db();
    let (mut cookie, _) = create_session(&db, SUBJECT, 1000.0).unwrap();
    let mut now = 1000.0;
    loop {
        now += 5.0 * 60.0 * 60.0;
        let used = session_for(&db, &cookie, now).unwrap();
        if now - 1000.0 > ABSOLUTE_SECONDS {
            assert_eq!(used, None);
            break;
        }
        let used = used.unwrap_or_else(|| panic!("in use at {now}"));
        if let Some(rotated) = used.rotated {
            cookie = rotated;
        }
    }
    assert_eq!(session_count(&db).unwrap(), 0);
}

// --- the deps overlordd builds ---

#[test]
fn the_enrollment_flag_outlives_the_rows_and_its_read_is_one_place() {
    let f = api_support::Fixture::new();
    let db = f.open_db();
    assert!(!enrolled_before(&db).unwrap());
    mark_enrolled(&db).unwrap();
    db.conn().execute("DELETE FROM web_passkeys", []).unwrap();
    assert!(enrolled_before(&db).unwrap());
}

#[tokio::test]
async fn web_deps_boots_the_auth_routes_beside_the_json_api_as_main_does() {
    let f = api_support::Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(web_deps(&f.open_db(), &f.env).unwrap());
    let app = api_support::app(deps);
    let nobody = api_support::As::Nobody;
    let health = api_support::send(&app, Method::GET, "/healthz", &nobody, None).await;
    assert_eq!(health.status, StatusCode::OK);
    let me = api_support::send(&app, Method::GET, "/api/auth/me", &nobody, None).await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    let tickets = api_support::get(&app, &format!("/api/tickets?project={PROJECT}")).await;
    assert_eq!(tickets.status, StatusCode::OK);
    assert_eq!(KEY, "/test/workspace");
}

#[test]
fn the_origins_are_overlord_web_origins_its_first_the_passkey_origin_by_default_loopback_and_vite()
{
    let f = api_support::Fixture::new();
    let db = f.open_db();
    let port = api_port(&f.env);
    let web = web_deps(&db, &f.env).unwrap();
    assert_eq!(web.origin, format!("http://localhost:{port}"));
    assert_eq!(
        WebGuards::default().origins(&f.env, Some(&web)),
        [
            format!("http://localhost:{port}"),
            format!("http://127.0.0.1:{port}"),
            "http://localhost:5173".to_owned(),
        ]
    );
    DaemonFile::of(&f.env)
        .write(
            "OVERLORD_WEB_ORIGINS",
            "https://workspace.example, http://localhost:5173",
        )
        .unwrap();
    let web = web_deps(&db, &f.env).unwrap();
    assert_eq!(web.origin, "https://workspace.example");
    assert_eq!(
        WebGuards::default().origins(&f.env, Some(&web)),
        ["https://workspace.example", "http://localhost:5173"]
    );
}

/// A passkey registered under the old principal `loup`, on a db schema step 86 then migrates, still signs in under
/// `user`, and a passkey added afterwards carries the user handle the first one was registered with: one account to
/// the authenticator.
#[tokio::test]
async fn a_passkey_registered_before_the_principal_rename_still_signs_in_and_a_new_one_keeps_its_user_handle()
 {
    let old = Server::with(None, |_, deps| {
        deps.web.as_mut().unwrap().subject = "loup".to_owned();
    });
    let enroll = [("x-overlord-enroll", ENROLL)];
    let options = old.options("/api/auth/register/options", &enroll).await;
    let old_handle = options["user"]["id"].clone();
    let mut soft = SoftPasskey::new(true);
    let registered = old
        .post(
            "/api/auth/register",
            &soft_registration(&mut soft, &options, ORIGIN),
            &enroll,
        )
        .await;
    assert_eq!(registered.status, StatusCode::OK, "{}", registered.text);
    let (id, passkey): (String, String) = old
        .db
        .conn()
        .query_row("SELECT id, passkey FROM web_passkeys", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();

    // The row as the previous release stored it, migrated by step 86.
    let migrated = rusqlite::Connection::open_in_memory().unwrap();
    overlord_db::migrate(&migrated, &overlord_db::MIGRATIONS[..85]).unwrap();
    migrated
        .execute(
            "INSERT INTO web_passkeys (id, subject, passkey, sign_count, created_ts) VALUES (?1, 'loup', ?2, 0, 1)",
            rusqlite::params![id, passkey],
        )
        .unwrap();
    overlord_db::migrate(&migrated, overlord_db::MIGRATIONS).unwrap();
    let (subject, handle): (String, String) = migrated
        .query_row("SELECT subject, user_handle FROM web_passkeys", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(subject, SUBJECT);
    assert_eq!(handle, subject_user_handle("loup").to_string());

    let s = Server::new(None);
    s.db.conn()
        .execute(
            "INSERT INTO web_passkeys (id, subject, user_handle, passkey, sign_count, created_ts) VALUES (?1, ?2, ?3, ?4, 0, 1)",
            rusqlite::params![id, subject, handle, passkey],
        )
        .unwrap();
    mark_enrolled(&s.db).unwrap();
    let login = s.soft_login(&mut soft).await;
    let added = s
        .options(
            "/api/auth/register/options",
            &session_headers(&login.cookie(), &login.csrf),
        )
        .await;
    assert_eq!(added["user"]["id"], old_handle);
    assert_eq!(added["user"]["name"], SUBJECT);
    let mut second = SoftPasskey::new(true);
    let stored = s
        .post(
            "/api/auth/register",
            &soft_registration(&mut second, &added, ORIGIN),
            &session_headers(&login.cookie(), &login.csrf),
        )
        .await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.text);
    let handles: Vec<String> =
        s.db.conn()
            .prepare("SELECT user_handle FROM web_passkeys ORDER BY created_ts")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
    assert_eq!(handles, [handle.clone(), handle]);
}
