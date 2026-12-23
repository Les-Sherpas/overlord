//! Sessions' client tokens against every route the spec lists: deny by default, the live-check reads alone, the
//! caller's own conversation alone, and every call audited as its session.

use crate::tests::api_support;

use std::sync::Arc;

use crate::api::ApiDeps;
use crate::api::openapi::document;
use crate::api::session_reads::read_allowed;
use crate::api::setup::CatalogFn;
use crate::store::tokens::{mint_session_token, mint_user_token};
use api_support::{As, Fixture, KEY, app, audit_rows, send};
use axum::Router;
use axum::http::{Method, StatusCode};

const SESSION: &str = "Ann";

/// Every method and path the document lists, under `/api` (the prefix dropped, as the allowlist reads it).
fn routes() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let paths = document()["paths"].as_object().unwrap();
    for (path, ops) in paths {
        for method in ops.as_object().unwrap().keys() {
            if ["get", "post", "put", "delete", "patch"].contains(&method.as_str()) {
                let path = path.strip_prefix("/api").unwrap_or(path);
                found.push((method.to_ascii_uppercase(), path.to_owned()));
            }
        }
    }
    found
}

/// `SESSION` for `{id}`, a placeholder for the other params.
fn fill(path: &str, session: &str) -> String {
    let mut out = path.replacen("{id}", session, 1);
    while let Some(open) = out.find('{') {
        let close = out[open..].find('}').unwrap() + open;
        out.replace_range(open..=close, "x");
    }
    out
}

/// The API at `T0`, no catalog, no Mimic (the world's home holds no control file), and `SESSION`'s client token.
struct Api {
    app: Router,
    f: Fixture,
    session: As,
}

fn api() -> Api {
    let f = Fixture::new();
    let mut deps: ApiDeps = f.deps();
    deps.token = "full-t0k".into();
    let catalog: CatalogFn = Arc::new(|| Box::pin(async { Ok(Vec::new()) }));
    deps.seams.settings.fetch_catalog = Some(catalog);
    // Minted once, as at the session's spawn: each mint opens the file db and writes twice.
    let token = mint_session_token(&f.open_db(), KEY, SESSION, 1.0).unwrap();
    Api {
        app: app(deps),
        f,
        session: As::Header(format!("Bearer {token}")),
    }
}

impl Api {
    /// `SESSION`'s token on `method path`, the workspace in the query; its status.
    async fn as_session(&self, method: &str, path: &str) -> StatusCode {
        let sep = if path.contains('?') { '&' } else { '?' };
        let url = format!("/api{path}{sep}project={}", KEY.replace('/', "%2F"));
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let body = (method != Method::GET && method != Method::DELETE).then_some("{}");
        send(&self.app, method, &url, &self.session, body)
            .await
            .status
    }
}

#[tokio::test]
async fn is_refused_on_every_route_the_allowlist_leaves_out_writes_first() {
    let a = api();
    let denied: Vec<_> = routes()
        .into_iter()
        .filter(|(m, p)| !read_allowed(m, &fill(p, SESSION), SESSION))
        .collect();
    assert!(denied.len() > 40, "{}", denied.len());
    let mut opened = Vec::new();
    for (method, path) in &denied {
        // `/auth/*` answers before any token; `POST /verb` and `POST /mcp` are a session's verbs, its access classes (and its role's tools)
        // deciding; `/artifacts` is a session's own to publish, list and end (`lavish_service` and `api_artifacts`
        // test who may).
        // `/vault/clean` and `POST /vault/scan` are every session's extensions' cleaning and secret scan.
        // `POST /github/token` is a session's GitHub token (`api_github` tests who may).
        if path.starts_with("/auth/")
            || (method == "POST" && path == "/github/token")
            || path.starts_with("/artifacts")
            || path == "/vault/clean"
            || (method == "POST" && path == "/vault/scan")
            || (method == "POST" && (path == "/verb" || path == "/mcp"))
            // Vigie's webhooks answer before any token too: their signature authenticates them.
            || (method == "POST" && path == "/vigie/events")
        {
            continue;
        }
        let status = a.as_session(method, &fill(path, SESSION)).await;
        // The Écluse route does not recognize client tokens at all.
        let expected = if path == "/internal/ecluse/v1/review-eligibility" {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::FORBIDDEN
        };
        if status != expected {
            opened.push(format!("{method} {path} {}", status.as_u16()));
        }
    }
    assert_eq!(opened, Vec::<String>::new());
}

#[tokio::test]
async fn session_status_exposes_runtime_metadata_not_launch_details() {
    let a = api();
    let mut running = api_support::running("/synthetic/session.jsonl");
    let synthetic = "invented-launch-detail-not-for-diagnostics";
    running.argv = vec![synthetic.to_owned()];
    running.failed = Some(synthetic.to_owned());
    a.f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Bob".to_owned(), Some(running));

    let url = format!(
        "/api/sessions/Bob/status?project={}",
        KEY.replace('/', "%2F")
    );
    let reply = send(&a.app, Method::GET, &url, &a.session, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let status = reply.json();
    assert_eq!(status["session"], "Bob");
    assert_eq!(status["ready"], true);
    assert_eq!(status["running"], true);
    assert_eq!(status["session_file"], "/synthetic/session.jsonl");
    assert!(!reply.text.contains(synthetic));
    assert!(status.get("env").is_none());
    assert!(status.get("spec").is_none());
}

#[tokio::test]
async fn opens_every_allowlisted_read_and_another_sessions_conversation_stays_closed() {
    let a = api();
    let allowed: Vec<_> = routes()
        .into_iter()
        .filter(|(m, p)| read_allowed(m, &fill(p, SESSION), SESSION))
        .collect();
    let mut paths: Vec<&str> = allowed.iter().map(|(_, p)| p.as_str()).collect();
    paths.sort_unstable();
    let mut expected = vec![
        "/agent-counts",
        "/credentials/{scope}/{name}",
        "/merge/slots/{number}",
        "/nodes/{name}",
        "/pulls",
        "/tags",
        "/ticket-states/{slug}",
        "/sessions",
        "/sessions/{id}/commands",
        "/sessions/{id}/events",
        "/sessions/{id}/last-request",
        "/sessions/{id}/models",
        "/sessions/{id}/status",
        "/sessions/{id}/thinking",
        "/sessions/{id}/transcript",
        "/sessions/{id}/tree",
        "/mimic",
        "/models",
        "/processes",
        "/snapshot",
        "/tickets",
        "/todos",
        "/upgrade",
        "/usage/status",
        "/workspaces",
    ];
    expected.sort_unstable();
    assert_eq!(paths, expected);
    for (method, path) in allowed.iter().filter(|(_, p)| !p.ends_with("/events")) {
        let status = a.as_session(method, &fill(path, SESSION)).await;
        assert_eq!(
            (
                path.as_str(),
                status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN
            ),
            (path.as_str(), false),
            "{status}"
        );
    }
    for own in ["transcript", "tree", "events", "commands"] {
        let status = a.as_session("GET", &format!("/sessions/Bob/{own}")).await;
        assert_eq!((own, status), (own, StatusCode::FORBIDDEN));
    }
    assert_ne!(
        a.as_session("GET", "/sessions/Bob/status").await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn keeps_settings_files_and_allowlist_names_closed() {
    let a = api();
    for path in [
        "/settings".to_owned(),
        "/settings/allowlists/whatsapp".to_owned(),
        "/files/read".to_owned(),
        format!("/sessions/{SESSION}/files"),
    ] {
        let status = a.as_session("GET", &path).await;
        assert_eq!(
            (path.as_str(), status),
            (path.as_str(), StatusCode::FORBIDDEN)
        );
    }
}

#[tokio::test]
async fn the_refusal_names_the_method_and_the_path() {
    let a = api();
    let res = send(&a.app, Method::GET, "/api/settings", &a.session, None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(
        res.error(),
        "a session's token opens its verbs and the live-check reads (GET), and GET /api/settings is not one"
    );
}

#[tokio::test]
async fn an_unknown_token_is_401() {
    let a = api();
    let url = format!("/api/snapshot?project={}", KEY.replace('/', "%2F"));
    let forged = As::Header(format!("Bearer ovl_a_{}", "x".repeat(43)));
    assert_eq!(
        send(&a.app, Method::GET, &url, &forged, None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn is_audited_as_its_session_refusals_included() {
    let a = api();
    a.as_session("GET", "/snapshot").await;
    a.as_session("GET", "/settings").await;
    let rows: Vec<_> = audit_rows(&a.f.open_db())
        .into_iter()
        .take(2)
        .map(|(subject, verb, target, outcome, _)| (subject, verb, target, outcome))
        .collect();
    let row = |target: &str, outcome: &str| {
        (
            Some("session:Ann".to_owned()),
            "read".to_owned(),
            Some(target.to_owned()),
            outcome.to_owned(),
        )
    };
    assert_eq!(
        rows,
        vec![row("/api/settings", "refused"), row("/api/snapshot", "ok")]
    );
}

/// A session's client token (minted at its spawn) opens the reads as that session; a newer spawn's token retires it, and
/// the user's own client token reaches what the bearer does.
#[tokio::test]
async fn a_client_token_proves_its_session_or_user() {
    let a = api();
    let url = format!("/api/snapshot?project={}", KEY.replace('/', "%2F"));
    let (first, user) = {
        let db = a.f.open_db();
        (
            mint_session_token(&db, KEY, SESSION, 1.0).unwrap(),
            mint_user_token(&db, "laptop", 1.0).unwrap(),
        )
    };
    let ann = As::Header(format!("Bearer {first}"));
    assert_eq!(
        send(&a.app, Method::GET, &url, &ann, None).await.status,
        StatusCode::OK
    );
    let res = send(&a.app, Method::GET, "/api/settings", &ann, None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    mint_session_token(&a.f.open_db(), KEY, SESSION, 2.0).unwrap();
    assert_eq!(
        send(&a.app, Method::GET, &url, &ann, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let user = As::Header(format!("Bearer {user}"));
    let settings = format!("/api/settings?project={}", KEY.replace('/', "%2F"));
    assert_eq!(
        send(&a.app, Method::GET, &settings, &user, None)
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_bare_session_s_token_proves_it() {
    let a = api();
    a.f.open_db()
        .conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, 'Bo', NULL, 1)",
            [KEY],
        )
        .unwrap();
    let url = format!("/api/snapshot?project={}", KEY.replace('/', "%2F"));
    let bo = As::Header(format!(
        "Bearer {}",
        mint_session_token(&a.f.open_db(), KEY, "Bo", 1.0).unwrap()
    ));
    assert_eq!(
        send(&a.app, Method::GET, &url, &bo, None).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_session_s_token_reaches_the_vault_cleaning_and_scan_but_not_the_pane() {
    let a = api();
    assert_eq!(a.as_session("GET", "/vault/clean").await, StatusCode::OK);
    // `{}` names no texts: the route answers it, the gate let it through.
    assert_eq!(
        a.as_session("POST", "/vault/clean").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a.as_session("POST", "/vault/scan").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(a.as_session("GET", "/vault").await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn vault_clean_masks_overlapping_registered_values_and_session_bearers() {
    let f = Fixture::new();
    let deps = f.deps();
    let cleaner = &deps.nodes.vault.cleaner;
    let bearer = format!("ovl_a_{}synthetic00", "0123abcd".repeat(4));
    let wrapped = format!("vault-prefix/{bearer}/vault-suffix");
    cleaner.add(&wrapped);
    // This registered value starts inside the bearer and ends beyond it.
    cleaner.add("synthetic00/continuation");
    let app = app(deps);
    let meta = "métadata ".repeat(50);
    let body = serde_json::json!({
        "texts": [
            format!("{meta}wrapped=\"{wrapped}\""),
            format!("authorization: Bearer {bearer}/continuation; done"),
            format!("authorization: Bearer {bearer}ready"),
        ]
    });
    let answer = send(
        &app,
        Method::POST,
        "/api/vault/clean",
        &As::Bearer,
        Some(&body.to_string()),
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(
        answer.json(),
        serde_json::json!({
            "texts": [
                format!("{meta}wrapped=\"[secret]\""),
                "authorization: Bearer [secret]; done",
                "authorization: Bearer [secret]ready",
            ]
        })
    );
}
