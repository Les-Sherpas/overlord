//! The terminal routes (`api::routes::terminals`): only the user's web session opens, attaches to or closes a terminal
//! (the bearer, a user's client token and a session's token are refused, and audited); a socket from another origin is
//! refused; a terminal opens in its ticket's worktree, its session's directory, or the workspace's home for the main
//! session, its shell told where it is. A scripted PTY stands in for the shell (`tests::terminals::FakePty`).

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use overlord_core::FixedClock;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::api_support::{
    self, As, Fixture, KEY, ORIGIN, Session, T0, app, audit_rows, send, sign_in,
};
use super::terminals::FakePty;
use crate::api::ApiDeps;
use crate::store::tickets::{self, NewTicket};
use crate::store::tokens::{mint_session_token, mint_user_token};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::terminal::Terminals;

struct Api {
    f: Fixture,
    app: Router,
    session: Session,
    pty: FakePty,
    terminals: Arc<Terminals>,
    home: tempfile::TempDir,
    worktree: tempfile::TempDir,
}

/// The workspace's home and a ticket `fix-login` held by Ann in its own worktree; the web app on; a signed-in session.
fn api() -> Api {
    let f = Fixture::new();
    let home = tempfile::tempdir().unwrap();
    let worktree = tempfile::tempdir().unwrap();
    let db = f.open_db();
    let home_dir = home.path().to_str().unwrap().to_owned();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            cwd: Some(&home_dir),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let wt = worktree.path().to_str().unwrap().to_owned();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "fix-login",
            title: "Fix login",
            session: Some("Ann"),
            worktree: Some(&wt),
            branch: Some("fix/login"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let mut deps: ApiDeps = f.deps();
    deps.web = Some(Fixture::web(true));
    let pty = FakePty::default();
    let terminals = Arc::new(Terminals::new(
        Arc::new(pty.clone()),
        Arc::clone(&deps.db),
        Arc::new(FixedClock::new(T0)),
        super::terminals::ledger(
            &tempfile::tempdir().unwrap().keep(),
            &super::terminals::FakeProcesses::default(),
        ),
    ));
    deps.terminals = Arc::clone(&terminals);
    let session = sign_in(&db, T0);
    Api {
        app: app(deps),
        f,
        session,
        pty,
        terminals,
        home,
        worktree,
    }
}

impl Api {
    async fn open(&self, who: &As, body: &Value) -> api_support::Answer {
        send(
            &self.app,
            Method::POST,
            "/api/terminals",
            who,
            Some(&body.to_string()),
        )
        .await
    }

    fn me(&self) -> As {
        As::Session(self.session.clone())
    }

    /// The newest audit row's `(subject, verb, target, outcome)`.
    fn last_audit(&self) -> (Option<String>, String, Option<String>, String) {
        let (subject, verb, target, outcome, _) =
            audit_rows(&self.f.open_db()).into_iter().next().unwrap();
        (subject, verb, target, outcome)
    }

    /// A socket request for terminal `id`, from `origin`, with the session's cookie when `signed_in`.
    async fn socket(&self, id: &str, origin: &str, who: Option<&As>) -> StatusCode {
        let mut req = Request::builder()
            .method(Method::GET)
            .uri(format!("/api/terminals/{id}/socket"))
            .header("origin", origin)
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        match who {
            Some(As::Session(s)) => req = req.header("cookie", s.cookie.as_str()),
            Some(As::Bearer) => {
                req = req.header("authorization", format!("Bearer {}", api_support::TOKEN));
            }
            Some(As::Header(h)) => req = req.header("authorization", h.as_str()),
            Some(As::Nobody) | None => {}
        }
        let mut req = req.body(Body::empty()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                50_000,
            ))));
        self.app.clone().oneshot(req).await.unwrap().status()
    }
}

#[tokio::test]
async fn a_ticket_opens_its_worktree_with_its_context_audited() {
    let a = api();
    let res = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "ticket": "fix-login", "cols": 100, "rows": 30 }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let body = res.json();
    assert_eq!(body["title"], "fix-login");
    assert_eq!(body["cwd"], a.worktree.path().to_str().unwrap());
    let shell = a.pty.shell(0);
    assert_eq!(shell.spec.cwd, a.worktree.path());
    assert_eq!((shell.spec.cols, shell.spec.rows), (100, 30));
    let var = |name: &str| {
        shell
            .spec
            .env
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(var("OVERLORD_TICKET").as_deref(), Some("fix-login"));
    assert_eq!(var("OVERLORD_SESSION").as_deref(), Some("Ann"));
    assert_eq!(var("OVERLORD_BRANCH").as_deref(), Some("fix/login"));
    assert_eq!(
        a.last_audit(),
        (
            Some("web:user".into()),
            "terminal.open".into(),
            Some("ticket fix-login".into()),
            "ok".into()
        )
    );
    assert!(a.terminals.get(body["id"].as_str().unwrap()).is_some());
    a.terminals.close_all().await;
}

#[tokio::test]
async fn the_main_session_opens_the_workspace_home_and_a_session_its_head_tickets_worktree() {
    let a = api();
    let main = a
        .open(&a.me(), &json!({ "project": KEY, "cols": 80, "rows": 24 }))
        .await;
    assert_eq!(main.status, StatusCode::OK, "{}", main.text);
    assert_eq!(main.json()["cwd"], a.home.path().to_str().unwrap());
    let named = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "session": "Lead", "cols": 80, "rows": 24 }),
        )
        .await;
    assert_eq!(named.json()["cwd"], a.home.path().to_str().unwrap());
    let ann = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "session": "Ann", "cols": 80, "rows": 24 }),
        )
        .await;
    assert_eq!(ann.json()["cwd"], a.worktree.path().to_str().unwrap());
    assert_eq!(ann.json()["title"], "Ann");
    a.terminals.close_all().await;
}

#[tokio::test]
async fn a_place_without_a_directory_is_refused_and_nothing_starts() {
    let a = api();
    // Bob holds no ticket and its host reports no working directory.
    let bob = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "session": "Bob", "cols": 80, "rows": 24 }),
        )
        .await;
    assert_eq!(bob.status, StatusCode::CONFLICT, "{}", bob.text);
    assert!(
        bob.error().contains("session Bob has no worktree"),
        "{}",
        bob.error()
    );
    let db = a.f.open_db();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "gone",
            worktree: Some("/nowhere/gone"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let gone = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "ticket": "gone", "cols": 80, "rows": 24 }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::CONFLICT);
    assert!(
        gone.error().contains("is not a directory"),
        "{}",
        gone.error()
    );
    let nobody = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "session": "Nobody", "cols": 80, "rows": 24 }),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    let tiny = a
        .open(&a.me(), &json!({ "project": KEY, "cols": 0, "rows": 24 }))
        .await;
    assert_eq!(tiny.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.pty.started(), 0);
}

#[tokio::test]
async fn only_the_users_web_session_opens_one_every_refusal_audited() {
    let a = api();
    let body = json!({ "project": KEY, "ticket": "fix-login", "cols": 80, "rows": 24 });
    let bearer = a.open(&As::Bearer, &body).await;
    assert_eq!(bearer.status, StatusCode::CONFLICT, "{}", bearer.text);
    assert_eq!(
        a.last_audit(),
        (
            Some("api".into()),
            "terminal.open".into(),
            Some("ticket fix-login".into()),
            "refused".into()
        )
    );
    let user = mint_user_token(&a.f.open_db(), "user", T0).unwrap();
    let client = a.open(&As::Header(format!("Bearer {user}")), &body).await;
    assert_eq!(client.status, StatusCode::CONFLICT);
    assert_eq!(a.last_audit().3, "refused");
    let ann = mint_session_token(&a.f.open_db(), KEY, "Ann", T0).unwrap();
    let session = a.open(&As::Header(format!("Bearer {ann}")), &body).await;
    assert_eq!(session.status, StatusCode::FORBIDDEN);
    assert_eq!(a.last_audit().0, Some("session:Ann".into()));
    assert_eq!(a.last_audit().3, "refused");
    let nobody = a.open(&As::Nobody, &body).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    // The session's own cookie without its CSRF token: the gate's mutation guard.
    let forged = As::Session(Session {
        cookie: a.session.cookie.clone(),
        csrf: "forged".into(),
    });
    let csrf = a.open(&forged, &body).await;
    assert_eq!(csrf.status, StatusCode::FORBIDDEN);
    assert_eq!(a.last_audit().3, "refused");
    assert_eq!(a.pty.started(), 0);
}

#[tokio::test]
async fn the_socket_is_the_users_session_from_the_apps_origin_alone() {
    let a = api();
    let opened = a
        .open(
            &a.me(),
            &json!({ "project": KEY, "ticket": "fix-login", "cols": 80, "rows": 24 }),
        )
        .await;
    let id = opened.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        a.socket(&id, ORIGIN, Some(&As::Bearer)).await,
        StatusCode::CONFLICT
    );
    let ann = mint_session_token(&a.f.open_db(), KEY, "Ann", T0).unwrap();
    assert_eq!(
        a.socket(&id, ORIGIN, Some(&As::Header(format!("Bearer {ann}"))))
            .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        a.socket(&id, "https://evil.example", Some(&a.me())).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        a.last_audit(),
        (
            Some("web:user".into()),
            "terminal.attach".into(),
            Some(id.clone()),
            "refused".into()
        )
    );
    assert_eq!(
        a.socket("feed", ORIGIN, Some(&a.me())).await,
        StatusCode::NOT_FOUND
    );
    // The user's session from the app's origin passes every check; an in-process request cannot be upgraded.
    assert_eq!(
        a.socket(&id, ORIGIN, Some(&a.me())).await,
        StatusCode::UPGRADE_REQUIRED
    );
    a.terminals.close_all().await;
}

#[tokio::test]
async fn closing_is_the_users_session_alone_and_ends_the_shell() {
    let a = api();
    let opened = a
        .open(&a.me(), &json!({ "project": KEY, "cols": 80, "rows": 24 }))
        .await;
    let id = opened.json()["id"].as_str().unwrap().to_owned();
    let path = format!("/api/terminals/{id}");
    let bearer = send(&a.app, Method::DELETE, &path, &As::Bearer, None).await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    assert!(a.terminals.get(&id).is_some());
    let mine = send(&a.app, Method::DELETE, &path, &a.me(), None).await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.text);
    assert_eq!(mine.json(), json!({ "closed": id }));
    assert_eq!(
        a.last_audit(),
        (
            Some("web:user".into()),
            "terminal.close".into(),
            Some(id.clone()),
            "ok".into()
        )
    );
    for _ in 0..200 {
        if a.terminals.get(&id).is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(a.terminals.get(&id).is_none());
    assert_eq!(*a.pty.shell(0).signals.lock().unwrap(), ["HUP"]);
    let again = send(&a.app, Method::DELETE, &path, &a.me(), None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}
