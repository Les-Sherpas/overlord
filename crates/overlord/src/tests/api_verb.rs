//! `POST /api/verb`: overlordd runs a verb for the client as the principal its credential proved, never as its own
//! environment says. Each leaf's access class is checked first, then the verb's own gates; the client's stdin rides
//! in the body; every run is audited as its caller.

use crate::tests::api_support;

use crate::store::tokens::{mint_session_token, mint_user_token};
use api_support::{As, Fixture, KEY, Session, T0, app, audit_rows, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

struct Api {
    app: Router,
    f: Fixture,
}

fn api() -> Api {
    let f = Fixture::new();
    let deps = f.deps();
    Api { app: app(deps), f }
}

impl Api {
    fn session(&self, name: &str) -> As {
        As::Header(format!(
            "Bearer {}",
            mint_session_token(&self.f.open_db(), KEY, name, 1.0).unwrap()
        ))
    }

    fn user(&self) -> As {
        As::Header(format!(
            "Bearer {}",
            mint_user_token(&self.f.open_db(), "laptop", 1.0).unwrap()
        ))
    }

    /// The verb `argv` run as `who`, with `extra` body fields; the answer's status and body.
    async fn run(&self, who: &As, argv: &[&str], extra: Value) -> (StatusCode, Value) {
        let mut body = json!({ "argv": argv });
        if let (Value::Object(body), Value::Object(extra)) = (&mut body, extra) {
            body.extend(extra);
        }
        let res = send(
            &self.app,
            Method::POST,
            "/api/verb",
            who,
            Some(&body.to_string()),
        )
        .await;
        (res.status, res.json())
    }

    /// The JSON the verb printed, refused or not, and its exit code.
    async fn printed(&self, who: &As, argv: &[&str]) -> (i64, Value) {
        let (status, ran) = self.run(who, argv, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{ran}");
        let stdout = ran["stdout"].as_str().unwrap();
        (
            ran["code"].as_i64().unwrap(),
            serde_json::from_str(stdout).unwrap_or_else(|_| panic!("{ran}")),
        )
    }
}

#[tokio::test]
async fn a_session_runs_as_its_token_says_in_its_own_workspace() {
    let a = api();
    let (code, out) = a.printed(&a.session("Ann"), &["whoami"]).await;
    assert_eq!(
        (code, out),
        (
            0,
            json!({ "session": "Ann", "key": KEY, "profile": "worker", "main": false })
        )
    );
    let (_, out) = a.printed(&a.session("Lead"), &["whoami"]).await;
    assert_eq!(
        (out["profile"].clone(), out["main"].clone()),
        (json!("lead"), json!(true))
    );
    let (code, out) = a
        .printed(&a.session("Ann"), &["whoami", "--project", "/elsewhere"])
        .await;
    assert_eq!(
        (code, out["error"].as_str().unwrap()),
        (
            1,
            "Ann acts in its own workspace /test/workspace, not in /elsewhere"
        )
    );
}

#[tokio::test]
async fn each_leafs_access_class_refuses_who_it_does_not_admit() {
    let a = api();
    let ann = a.session("Ann");
    for (argv, said) in [
        (
            &["subject", "add", "--slug", "x"][..],
            "only Lead, this workspace's main session, runs `overlord subject add` (you are Ann): message it (`write` to its `agent://<pid>`)",
        ),
        (
            &["secret", "list"][..],
            "only the user runs `overlord secret list` (you are Ann)",
        ),
        (
            &["backup", "list"][..],
            "`overlord backup list` runs where it is typed, never through overlordd",
        ),
    ] {
        let (code, out) = a.printed(&ann, argv).await;
        assert_eq!(
            (code, out["error"].as_str().unwrap()),
            (1, said),
            "{argv:?}"
        );
    }
    let (_, out) = a.printed(&a.user(), &["backup", "list"]).await;
    assert_eq!(
        out["error"],
        "`overlord backup list` runs where it is typed, never through overlordd"
    );
    // overlordd's own bearer is no session: a session-only verb refuses it.
    let (code, out) = a.printed(&As::Bearer, &["whoami", "--project", KEY]).await;
    assert_eq!(code, 1);
    assert!(
        out["error"].as_str().unwrap().starts_with("no caller"),
        "{out}"
    );
}

#[tokio::test]
async fn the_users_token_sends_stdin_and_the_verb_reads_the_clients_never_overlordds() {
    let a = api();
    let user = a.user();
    let text = "Write as the user would. {{ OPEN }} {{ CLOSE }} {{ MESSAGES }}\n";
    let argv = [
        "prompt",
        "set",
        "--project",
        KEY,
        "--id",
        "chat-titles",
        "--stdin",
    ];
    let body = json!({ "stdin": STANDARD.encode(text) });
    let (_, waiting) = a.run(&user, &argv, body.clone()).await;
    assert_eq!(waiting["code"].as_i64(), Some(2), "{waiting}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    crate::approvals::decide(&a.f.open_db(), 1, true, now).unwrap();
    let (status, ran) = a.run(&user, &argv, body).await;
    assert_eq!(
        (status, ran["code"].as_i64()),
        (StatusCode::OK, Some(0)),
        "{ran}"
    );
    let (_, shown) = a
        .run(
            &user,
            &["prompt", "show", "--project", KEY, "--id", "chat-titles"],
            json!({}),
        )
        .await;
    assert!(
        shown["stdout"]
            .as_str()
            .unwrap()
            .contains("Write as the user would."),
        "{shown}"
    );
    // A session's attempt is refused before the verb reads anything.
    let (_, out) = a
        .printed(
            &a.session("Lead"),
            &["prompt", "set", "--id", "chat-titles", "--stdin"],
        )
        .await;
    assert_eq!(
        out["error"],
        "only the user runs `overlord prompt set` (you are Lead)"
    );
}

#[tokio::test]
async fn an_unknown_token_runs_no_verb_and_every_run_is_audited_as_its_caller() {
    let a = api();
    let forged = As::Header(format!("Bearer ovl_a_{}", "x".repeat(43)));
    let (status, _) = a.run(&forged, &["whoami"], json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    a.printed(&a.session("Ann"), &["whoami"]).await;
    a.printed(&a.session("Ann"), &["secret", "list"]).await;
    let rows: Vec<_> = audit_rows(&a.f.open_db())
        .into_iter()
        .filter(|row| row.1 == "verb.run")
        .map(|(subject, _, target, outcome, detail)| (subject, target, outcome, detail))
        .collect();
    let row = |target: &str, outcome: &str, detail: &str| {
        (
            Some("session:Ann".to_owned()),
            Some(target.to_owned()),
            outcome.to_owned(),
            Some(detail.to_owned()),
        )
    };
    assert_eq!(
        rows,
        vec![
            row("secret list", "refused", "exit 1"),
            row("whoami", "ok", "exit 0")
        ]
    );
}

#[tokio::test]
async fn a_sessions_poll_writes_no_audit_row_unless_it_is_refused() {
    let a = api();
    let (code, out) = a
        .printed(&a.session("Ann"), &["guard", "facts", "--project", KEY])
        .await;
    assert_eq!(code, 0, "{out}");
    let (code, _) = a
        .printed(
            &a.session("Ann"),
            &["guard", "facts", "--project", "/elsewhere"],
        )
        .await;
    assert_eq!(code, 1);
    let rows: Vec<_> = audit_rows(&a.f.open_db())
        .into_iter()
        .filter(|row| row.1 == "verb.run")
        .map(|(_, _, target, outcome, _)| (target, outcome))
        .collect();
    assert_eq!(
        rows,
        vec![(Some("guard facts".to_owned()), "refused".to_owned())]
    );
}

#[tokio::test]
async fn the_main_session_runs_a_main_verb_and_a_workspace_name_is_its_own_workspace() {
    let a = api();
    let main = a.session("Lead");
    let (code, out) = a.printed(&main, &["cron", "list"]).await;
    assert_eq!(code, 0, "{out}");
    let (code, out) = a.printed(&a.session("Ann"), &["cron", "list"]).await;
    assert_eq!(
        (code, out["error"].as_str().unwrap()),
        (
            1,
            "only Lead, this workspace's main session, runs `overlord cron list` (you are Ann): message it (`write` to its `agent://<pid>`)"
        )
    );
    a.f.open_db()
        .conn()
        .execute("UPDATE workspaces SET name='mine' WHERE key=?", [KEY])
        .unwrap();
    let (code, out) = a.printed(&main, &["whoami", "--project", "mine"]).await;
    assert_eq!((code, &out["key"]), (0, &json!(KEY)), "{out}");
}

#[tokio::test]
async fn a_session_runs_verbs_as_the_user_with_its_csrf_token_only() {
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let a = Api { app: app(deps), f };
    let session = sign_in(&a.f.open_db(), T0);
    let (code, out) = a
        .printed(
            &As::Session(session.clone()),
            &["cron", "list", "--project", KEY],
        )
        .await;
    assert_eq!(code, 0, "{out}");
    let forged = As::Session(Session {
        csrf: "not-the-token".into(),
        ..session
    });
    let (status, _) = a
        .run(&forged, &["cron", "list", "--project", KEY], json!({}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_file_the_client_did_not_send_is_never_read_on_overlordds_disk() {
    let a = api();
    let on_server = a.f.world.root().join("body.md");
    std::fs::write(&on_server, "from overlordd's disk").unwrap();
    let path = on_server.to_str().unwrap();
    let argv = [
        "dispatch",
        "--to",
        "Ann",
        "--slug",
        "s",
        "--title",
        "T",
        "--body-file",
        path,
    ];
    let (status, ran) = a.run(&a.session("Lead"), &argv, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ran["code"], 1, "{ran}");
    assert!(
        ran["stderr"]
            .as_str()
            .unwrap()
            .contains(&format!("{path}: the client sent no copy of it")),
        "{ran}"
    );
}
