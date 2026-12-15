//! The web app's auth under `/api/auth`, signed in with Google against a fake Google (`auth_support`): the start, the
//! callback and the paste, each refusal and its slug, the allowlist, and the sessions they open.

use crate::tests::api_support;
use crate::tests::auth_support;

use crate::api::WebGuards;
use crate::api::auth::limits::Limiter;
use crate::api::auth::sessions::{
    ABSOLUTE_SECONDS, SESSION_SECONDS, create_session, csrf_ok, live_session, revoke_all,
    session_count, session_for,
};
use crate::api::web::web_deps;
use crate::config::daemon::DaemonFile;
use crate::secrets::{PutKind, Scope, SecretStore};
use api_support::{KEY, ORIGIN, SUBJECT, TOKEN, audit_rows};
use auth_support::{EMAIL, GOOGLE, Server, login_of, query_of, sid_of};
use axum::http::{Method, StatusCode};
use overlord_core::http::urlencode;
use overlord_core::state::api_port;
use serde_json::json;

const PROJECT: &str = "%2Ftest%2Fworkspace";
const LOCAL: &str = "localhost:7380";
const TAILNET: &str = "overlord.tailnet.ts.net";

fn session_headers<'a>(cookie: &'a str, csrf: &'a str) -> [(&'a str, &'a str); 2] {
    [("cookie", cookie), ("x-overlord-csrf", csrf)]
}

/// Where a navigation answer sends the browser.
fn location(answer: &api_support::Answer) -> &str {
    assert_eq!(answer.status, StatusCode::FOUND, "{}", answer.text);
    answer.header("location").unwrap()
}

fn challenge_rows(s: &Server) -> i64 {
    s.db.conn()
        .query_row("SELECT count(*) FROM web_challenges", [], |r| r.get(0))
        .unwrap()
}

// --- the sign-in ---

#[tokio::test]
async fn a_sign_in_exchanges_the_code_with_the_kept_verifier_and_returns_signed_in_to_its_redirect()
{
    let s = Server::new(None);
    let started = s.start(LOCAL, Some("/tickets?project=x")).await;
    assert_eq!(started.header("cache-control"), Some("no-store"));
    let to_google = location(&started).to_owned();
    let asked = query_of(&to_google);
    assert_eq!(
        asked["redirect_uri"],
        "http://localhost:7380/api/auth/google/callback"
    );
    let (code, state) = s.google.consent(&to_google, EMAIL, true);
    let back = s.callback(LOCAL, &code, &state).await;
    assert_eq!(location(&back), "/tickets?project=x");
    let login = login_of(&back);
    // The fake Google answered the exchange only for the verifier whose S256 the authorization carried and the very
    // redirect URI it named.
    let exchanged = &s.google.exchanges()[0];
    assert_eq!(exchanged["redirect_uri"], asked["redirect_uri"]);
    assert_eq!(exchanged["grant_type"], "authorization_code");
    let me = s.get("/api/auth/me", &[("cookie", &login.cookie())]).await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.json()["subject"], SUBJECT);
    assert_eq!(me.json()["csrf"], login.csrf.as_str());
    let row = &audit_rows(&s.db)[0];
    assert_eq!(
        (
            row.0.as_deref(),
            row.1.as_str(),
            row.2.as_deref(),
            row.3.as_str()
        ),
        (Some(SUBJECT), "auth.login", Some(EMAIL), "ok")
    );
}

#[tokio::test]
async fn a_state_signs_in_once_a_replayed_or_unknown_one_lands_on_expired_with_no_audit_row() {
    let s = Server::new(None);
    let (code, state) = s.consented(LOCAL, EMAIL, true).await;
    login_of(&s.callback(LOCAL, &code, &state).await);
    let rows = audit_rows(&s.db).len();
    let replay = s.callback(LOCAL, &code, &state).await;
    assert_eq!(location(&replay), "/login?error=expired");
    assert_eq!(sid_of(&replay), "");
    let unknown = s.callback(LOCAL, &code, "made-up").await;
    assert_eq!(location(&unknown), "/login?error=expired");
    let stateless = s
        .get("/api/auth/google/callback?code=c", &[("host", LOCAL)])
        .await;
    assert_eq!(location(&stateless), "/login?error=expired");
    assert_eq!(s.google.exchanges().len(), 1, "Google was asked once");
    assert_eq!(audit_rows(&s.db).len(), rows);
}

#[tokio::test]
async fn a_state_is_void_after_five_minutes_and_a_later_start_sweeps_its_row() {
    let s = Server::new(None);
    let (code, state) = s.consented(LOCAL, EMAIL, true).await;
    s.start(LOCAL, None).await;
    assert_eq!(challenge_rows(&s), 2);
    s.advance(5.0 * 60.0 + 1.0);
    let late = s.callback(LOCAL, &code, &state).await;
    assert_eq!(location(&late), "/login?error=expired");
    s.start(LOCAL, None).await;
    assert_eq!(challenge_rows(&s), 1, "the expired rows are swept");
}

#[tokio::test]
async fn an_address_off_the_list_or_unverified_is_not_allowed_and_audited_with_it() {
    let s = Server::new(None);
    for (email, verified, why) in [
        (
            "mallory@example.com",
            true,
            "OVERLORD_AUTH_ALLOW does not list this address",
        ),
        (EMAIL, false, "Google has not verified this address"),
    ] {
        let back = s.sign_in_as(email, verified).await;
        assert_eq!(location(&back), "/login?error=not-allowed", "{email}");
        assert_eq!(sid_of(&back), "");
        let row = &audit_rows(&s.db)[0];
        assert_eq!(
            (
                row.0.as_deref(),
                row.1.as_str(),
                row.2.as_deref(),
                row.3.as_str()
            ),
            (None, "auth.login", Some(email), "refused")
        );
        assert_eq!(row.4.as_deref(), Some(why));
    }
    assert_eq!(session_count(&s.db).unwrap(), 0);
}

#[tokio::test]
async fn a_code_google_refuses_or_never_sent_is_an_exchange_refusal() {
    let s = Server::new(None);
    let (_, state) = s.consented(LOCAL, EMAIL, true).await;
    let query = urlencode(&[("error", "access_denied"), ("state", &state)]);
    let denied = s
        .get(
            &format!("/api/auth/google/callback?{query}"),
            &[("host", LOCAL)],
        )
        .await;
    assert_eq!(location(&denied), "/login?error=exchange");
    assert_eq!(
        audit_rows(&s.db)[0].4.as_deref(),
        Some("Google sent no code: access_denied")
    );
    assert_eq!(s.google.exchanges(), []);
    s.google.refuse_codes();
    let refused = s.sign_in_as(EMAIL, true).await;
    assert_eq!(location(&refused), "/login?error=exchange");
    let row = &audit_rows(&s.db)[0];
    assert_eq!(row.3, "refused");
    assert!(
        row.4
            .as_deref()
            .unwrap()
            .starts_with("the token endpoint refused the code"),
        "{row:?}"
    );
    assert_eq!(session_count(&s.db).unwrap(), 0);
}

#[tokio::test]
async fn with_nobody_allowed_the_start_goes_back_disabled_and_a_pending_sign_in_ends_disabled() {
    let nobody = Server::with(None, |_, deps| {
        deps.env = deps.env.clone().with("OVERLORD_AUTH_ALLOW", "");
    });
    let started = nobody.start(LOCAL, None).await;
    assert_eq!(location(&started), "/login?error=disabled");
    assert_eq!(challenge_rows(&nobody), 0);

    // The list emptied between the start and Google's redirect: the file's value wins over the environment's.
    let s = Server::new(None);
    let (code, state) = s.consented(LOCAL, EMAIL, true).await;
    DaemonFile::of(&s.env)
        .write("OVERLORD_AUTH_ALLOW", " , ")
        .unwrap();
    let back = s.callback(LOCAL, &code, &state).await;
    assert_eq!(location(&back), "/login?error=disabled");
    assert_eq!(s.google.exchanges(), []);
    let row = &audit_rows(&s.db)[0];
    assert_eq!(
        (row.3.as_str(), row.4.as_deref()),
        ("refused", Some("OVERLORD_AUTH_ALLOW lists nobody"))
    );
}

#[tokio::test]
async fn the_allowlist_matches_any_case_and_an_edit_of_overlordd_json_holds_at_the_next_sign_in() {
    let s = Server::with(None, |_, deps| {
        deps.env = deps.env.clone().with(
            "OVERLORD_AUTH_ALLOW",
            " Ada@Example.COM , grace@example.com",
        );
    });
    login_of(&s.sign_in_as("ADA@example.com", true).await);
    DaemonFile::of(&s.env)
        .write("OVERLORD_AUTH_ALLOW", "grace@example.com")
        .unwrap();
    let ada = s.sign_in_as(EMAIL, true).await;
    assert_eq!(location(&ada), "/login?error=not-allowed");
    login_of(&s.sign_in_as("Grace@Example.com", true).await);
}

#[tokio::test]
async fn a_redirect_off_this_origin_returns_to_the_root() {
    let s = Server::new(None);
    for redirect in [
        "https://evil.test/x",
        "//evil.test/x",
        "/\\evil.test",
        "tickets",
    ] {
        let started = s.start(LOCAL, Some(redirect)).await;
        let (code, state) = s.google.consent(location(&started), EMAIL, true);
        let back = s.callback(LOCAL, &code, &state).await;
        assert_eq!(location(&back), "/", "{redirect}");
    }
    let (code, state) = s.consented(LOCAL, EMAIL, true).await;
    assert_eq!(location(&s.callback(LOCAL, &code, &state).await), "/");
}

#[tokio::test]
async fn off_loopback_google_returns_to_this_listener_on_127_0_0_1() {
    let s = Server::new(None);
    let port = api_port(&s.env);
    let loopback = format!("http://127.0.0.1:{port}/api/auth/google/callback");
    for host in [TAILNET, "127.0.0.1.evil.test:80", "localhost:7380/x"] {
        let started = s.start(host, None).await;
        assert_eq!(
            query_of(location(&started))["redirect_uri"],
            loopback,
            "{host}"
        );
    }
    let started = s.start("127.0.0.1:9000", None).await;
    assert!(location(&started).starts_with(&format!("{GOOGLE}/auth?")));
    assert_eq!(
        query_of(location(&started))["redirect_uri"],
        "http://127.0.0.1:9000/api/auth/google/callback"
    );
}

/// The server, its client of type `kind` (`OVERLORD_GOOGLE_CLIENT_TYPE`).
fn client_of(kind: &str) -> Server {
    let kind = kind.to_owned();
    Server::with(None, move |_, deps| {
        deps.env = deps.env.clone().with("OVERLORD_GOOGLE_CLIENT_TYPE", &kind);
    })
}

#[tokio::test]
async fn a_web_client_returns_to_the_web_origin_of_the_host_and_signs_in_there_with_no_paste() {
    let s = client_of("web");
    let host = ORIGIN.split_once("://").unwrap().1;
    let started = s.start(host, Some("/tickets")).await;
    let to_google = location(&started).to_owned();
    assert_eq!(
        query_of(&to_google)["redirect_uri"],
        format!("{ORIGIN}/api/auth/google/callback")
    );
    let (code, state) = s.google.consent(&to_google, EMAIL, true);
    let back = s.callback(host, &code, &state).await;
    assert_eq!(location(&back), "/tickets");
    assert_eq!(
        s.google.exchanges()[0]["redirect_uri"],
        format!("{ORIGIN}/api/auth/google/callback")
    );
    let port = api_port(&s.env);
    // A Host that is another listed origin's returns there; one no origin lists, to the web origin, never to loopback.
    let local = format!("localhost:{port}");
    for (host, origin) in [
        (local.as_str(), format!("http://{local}")),
        (TAILNET, ORIGIN.to_owned()),
    ] {
        let started = s.start(host, None).await;
        assert_eq!(
            query_of(location(&started))["redirect_uri"],
            format!("{origin}/api/auth/google/callback"),
            "{host}"
        );
    }
}

#[tokio::test]
async fn a_client_type_neither_desktop_nor_web_starts_no_sign_in() {
    let s = client_of("Web app");
    let started = s.start(LOCAL, None).await;
    assert_ne!(started.status, StatusCode::FOUND, "{}", started.text);
    assert!(
        started.text.contains("OVERLORD_GOOGLE_CLIENT_TYPE"),
        "{}",
        started.text
    );
    assert_eq!(challenge_rows(&s), 0);
    let s = client_of("desktop");
    let started = s.start(TAILNET, None).await;
    assert_eq!(
        query_of(location(&started))["redirect_uri"],
        format!(
            "http://127.0.0.1:{}/api/auth/google/callback",
            api_port(&s.env)
        )
    );
}

// --- the paste ---

/// The callback's address a browser on another machine ended on, with Google's `code` and `state`.
fn pasted(s: &Server, code: &str, state: &str) -> String {
    format!(
        "http://127.0.0.1:{}/api/auth/google/callback?{}",
        api_port(&s.env),
        urlencode(&[("code", code), ("state", state)])
    )
}

// Non-ASCII cannot stand in a `Location`; the session still opens, at the root.
#[tokio::test]
async fn a_non_ascii_redirect_returns_to_the_root() {
    let s = Server::new(None);
    let started = s.start(LOCAL, Some("/café")).await;
    let (code, state) = s.google.consent(location(&started), EMAIL, true);
    assert_eq!(location(&s.callback(LOCAL, &code, &state).await), "/");
}

#[tokio::test]
async fn an_install_without_its_own_client_id_or_secret_never_goes_to_google() {
    for missing in ["OVERLORD_GOOGLE_CLIENT_ID", "OVERLORD_GOOGLE_CLIENT_SECRET"] {
        let s = Server::with(None, |_, deps| {
            deps.env = deps.env.clone().without(missing);
        });
        let started = s.start(LOCAL, None).await;
        assert_eq!(location(&started), "/login?error=unconfigured", "{missing}");
        assert_eq!(challenge_rows(&s), 0, "{missing}");
    }
}

#[tokio::test]
async fn a_client_set_in_overlordd_json_and_the_secrets_store_signs_in() {
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let identity = age::x25519::Identity::generate();
    let s = Server::with(None, |fixture, deps| {
        let keys = fixture.world.root().join("keys.txt");
        std::fs::write(
            &keys,
            format!(
                "{}\n",
                age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
            ),
        )
        .unwrap();
        deps.env = deps
            .env
            .clone()
            .without("OVERLORD_GOOGLE_CLIENT_ID")
            .without("OVERLORD_GOOGLE_CLIENT_SECRET")
            .with("SOPS_AGE_KEY_FILE", keys.to_string_lossy())
            .with(
                "OVERLORD_BACKUP_RECIPIENT",
                identity.to_public().to_string(),
            );
        DaemonFile::of(&deps.env)
            .write("OVERLORD_GOOGLE_CLIENT_ID", auth_support::CLIENT_ID)
            .unwrap();
        SecretStore::new(&fixture.open_db(), &deps.env)
            .put(
                Scope::Perso,
                "GOOGLE_CLIENT_SECRET",
                auth_support::CLIENT_SECRET,
                api_support::T0,
                PutKind::Set,
                false,
            )
            .unwrap();
    });
    login_of(&s.sign_in_as(EMAIL, true).await);
    let read = SecretStore::new(&s.db, &s.env)
        .stored_one(Scope::Perso, "GOOGLE_CLIENT_SECRET")
        .unwrap()
        .unwrap();
    assert!(read.last_read_ts.is_some());
}

#[test]
fn the_client_id_row_refuses_a_pasted_secret_and_anything_but_a_google_client_id() {
    use crate::api::auth::google::check_client_id;
    let pasted = format!("{}-{}", "GOCSPX", "x".repeat(28));
    let refused = check_client_id(&pasted).unwrap_err();
    assert!(
        refused.message().contains("GOOGLE_CLIENT_SECRET"),
        "{}",
        refused.message()
    );
    assert!(!refused.message().contains(&pasted));
    assert!(check_client_id("my client").is_err());
    assert!(check_client_id("123-abc.example.com").is_err());
    check_client_id("123-abc.apps.googleusercontent.com").unwrap();
}

#[tokio::test]
async fn a_pasted_callback_signs_in_on_the_origin_that_sent_it_once() {
    let s = Server::new(None);
    let (code, state) = s.consented(TAILNET, EMAIL, true).await;
    let url = pasted(&s, &code, &state);
    let signed = s
        .post("/api/auth/google/paste", &json!({ "url": url }), &[])
        .await;
    assert_eq!(signed.status, StatusCode::OK, "{}", signed.text);
    assert_eq!(signed.json(), json!({}));
    let login = login_of(&signed);
    let me = s.get("/api/auth/me", &[("cookie", &login.cookie())]).await;
    assert_eq!(me.json()["csrf"], login.csrf.as_str());
    assert_eq!(
        s.google.exchanges()[0]["redirect_uri"],
        url.split('?').next().unwrap()
    );
    let again = s
        .post("/api/auth/google/paste", &json!({ "url": url }), &[])
        .await;
    assert_eq!(again.status, StatusCode::FORBIDDEN);
    assert_eq!(again.error(), "expired");
}

#[tokio::test]
async fn a_pasted_refusal_answers_its_slug() {
    let s = Server::new(None);
    let (code, state) = s.consented(TAILNET, "mallory@example.com", true).await;
    let refused = s
        .post(
            "/api/auth/google/paste",
            &json!({ "url": pasted(&s, &code, &state) }),
            &[],
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.error(), "not-allowed");
    assert_eq!(sid_of(&refused), "");
}

#[tokio::test]
async fn a_paste_from_another_origin_is_refused_unaudited_and_leaves_the_state_alive() {
    let s = Server::new(None);
    let (code, state) = s.consented(TAILNET, EMAIL, true).await;
    let body = json!({ "url": pasted(&s, &code, &state) });
    let rows = audit_rows(&s.db).len();
    for origin in [Some("https://evil.test"), None] {
        let mut headers = vec![("content-type", "application/json")];
        headers.extend(origin.map(|o| ("origin", o)));
        let answer = s
            .raw(
                Method::POST,
                "/api/auth/google/paste",
                &headers,
                Some(&body.to_string()),
            )
            .await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{origin:?}");
        assert_eq!(answer.error(), "origin mismatch");
    }
    assert_eq!(audit_rows(&s.db).len(), rows);
    let signed = s.post("/api/auth/google/paste", &body, &[]).await;
    assert_eq!(signed.status, StatusCode::OK, "{}", signed.text);
}

#[tokio::test]
async fn a_paste_that_is_no_callback_url_is_a_400_after_the_guards() {
    let s = Server::new(None);
    for body in [
        json!({}),
        json!({ "url": "" }),
        json!({ "url": "not a url" }),
        json!({ "url": "http://127.0.0.1:7380/api/auth/google/callback?code=c" }),
    ] {
        let answer = s.post("/api/auth/google/paste", &body, &[]).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(answer.error(), "the body is no callback URL");
    }
    let raw = s
        .raw(
            Method::POST,
            "/api/auth/google/paste",
            &[("origin", ORIGIN)],
            Some("nope"),
        )
        .await;
    assert_eq!(raw.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_oversized_paste_is_refused_before_it_is_parsed() {
    let s = Server::new(None);
    let body = "x".repeat(70 * 1024);
    let answer = s
        .raw(
            Method::POST,
            "/api/auth/google/paste",
            &[("content-type", "application/json"), ("origin", ORIGIN)],
            Some(&body),
        )
        .await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// --- the buckets ---

#[tokio::test]
async fn starts_are_rate_limited_per_address_and_one_address_leaves_the_others_alone() {
    let s = Server::new(Some("127.0.0.1"));
    let start = |ip: &'static str| {
        let s = &s;
        async move {
            s.get("/api/auth/google/start", &[("x-forwarded-for", ip)])
                .await
        }
    };
    for _ in 0..5 {
        assert_eq!(start("203.0.113.9").await.status, StatusCode::FOUND);
    }
    let spent = start("203.0.113.9").await;
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many logins from this address");
    // A second client behind the same proxy is not locked out by the first one's spending.
    assert_eq!(start("203.0.113.10").await.status, StatusCode::FOUND);
}

#[tokio::test]
async fn the_service_wide_login_bucket_stops_a_spread_of_addresses() {
    let s = Server::new(Some("127.0.0.1"));
    for n in 0..120 {
        let ip = format!("198.51.100.{n}");
        let answer = s
            .get("/api/auth/google/start", &[("x-forwarded-for", &ip)])
            .await;
        assert_eq!(answer.status, StatusCode::FOUND, "{ip}: {}", answer.text);
    }
    let spent = s
        .get(
            "/api/auth/google/start",
            &[("x-forwarded-for", "198.51.100.200")],
        )
        .await;
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many logins in flight");
}

#[tokio::test]
async fn callbacks_and_pastes_share_a_per_address_bucket() {
    let s = Server::new(Some("127.0.0.1"));
    let paste = |ip: &'static str| {
        let s = &s;
        async move {
            s.post(
                "/api/auth/google/paste",
                &json!({}),
                &[("x-forwarded-for", ip)],
            )
            .await
        }
    };
    for _ in 0..5 {
        assert_eq!(paste("203.0.113.9").await.status, StatusCode::BAD_REQUEST);
    }
    for _ in 0..5 {
        let back = s
            .get(
                "/api/auth/google/callback?state=x",
                &[("x-forwarded-for", "203.0.113.9")],
            )
            .await;
        assert_eq!(location(&back), "/login?error=expired");
    }
    let spent = paste("203.0.113.9").await;
    assert_eq!(spent.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(spent.error(), "too many attempts from this address");
    let callback = s
        .get(
            "/api/auth/google/callback?state=x",
            &[("x-forwarded-for", "203.0.113.9")],
        )
        .await;
    assert_eq!(callback.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(paste("203.0.113.10").await.status, StatusCode::BAD_REQUEST);
}

// --- the session a sign-in opened ---

#[tokio::test]
async fn logout_needs_the_csrf_header_then_clears_the_cookies_and_every_session() {
    let s = Server::new(None);
    let login = s.signed_in().await;
    let cookie = login.cookie();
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

#[tokio::test]
async fn a_mutation_from_another_origin_or_with_no_csrf_is_refused() {
    let s = Server::new(None);
    let login = s.signed_in().await;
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
    let login = s.signed_in().await;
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
    let login = s.signed_in().await;
    s.advance(7.0 * 60.0 * 60.0); // past half the 12 h life: the next use rotates the id
    let bad_csrf = s
        .post(
            "/api/auth/logout",
            &json!({}),
            &session_headers(&login.cookie(), "nope"),
        )
        .await;
    assert_eq!(bad_csrf.status, StatusCode::FORBIDDEN);
    assert_ne!(sid_of(&bad_csrf), "");
}

#[tokio::test]
async fn a_rotated_session_survives_the_grace_id_and_the_cookie_both_answer_me() {
    let s = Server::new(None);
    let login = s.signed_in().await;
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
    for path in ["/api/auth/me", "/api/auth/google/start"] {
        let answer =
            api_support::send(&app, Method::GET, path, &api_support::As::Nobody, None).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            answer.error(),
            "the web app is off: this overlordd serves the JSON API alone"
        );
    }
}

#[tokio::test]
async fn the_passkey_routes_are_gone() {
    let s = Server::new(None);
    for path in [
        "/api/auth/register/options",
        "/api/auth/register",
        "/api/auth/login/options",
        "/api/auth/login",
        "/api/auth/passkeys",
    ] {
        let answer = s.post(path, &json!({}), &[]).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
    }
    for path in ["/api/auth/passkeys", "/api/auth/enrollment"] {
        assert_eq!(
            s.get(path, &[]).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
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

#[tokio::test]
async fn web_deps_boots_the_auth_routes_beside_the_json_api_as_main_does() {
    let f = api_support::Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(web_deps(&f.env));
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
fn the_origins_are_overlord_web_origins_its_first_the_web_origin_by_default_loopback_and_vite() {
    let f = api_support::Fixture::new();
    let port = api_port(&f.env);
    let web = web_deps(&f.env);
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
    let web = web_deps(&f.env);
    assert_eq!(web.origin, "https://workspace.example");
    assert_eq!(
        WebGuards::default().origins(&f.env, Some(&web)),
        ["https://workspace.example", "http://localhost:5173"]
    );
}
