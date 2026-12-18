//! `POST /sessions/{id}/ticket-from-message`: a chat message spun off as a ticket dispatched like `overlord dispatch`.

use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::api_support::{As, Fixture, KEY, T0, app, audit_rows, send, sign_in};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const PATH: &str = "/api/sessions/Ann/ticket-from-message?project=%2Ftest%2Fworkspace";

fn message(title: &str) -> Value {
    json!({
        "entry_key": "assistant:7",
        "author": "Ann",
        "said_ts": 1_800_000_000_123_i64,
        "text": "Fold the guard into one pass.\n\nIt reads twice now.",
        "title": title,
        "profile": "documentalist",
    })
}

struct Api {
    f: Fixture,
    router: axum::Router,
    cookie: As,
}

fn api() -> Api {
    let f = Fixture::new();
    init_workspace(
        &f.open_db(),
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            pane: Some("p0"),
            model: Some("openrouter/deepseek/deepseek-v4.1-flash-1017"),
            home: Some("w"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web());
    deps.seams.panel.exec = Some(std::sync::Arc::new(overlord_core::exec::FakeExec::new()));
    let router = app(deps);
    let cookie = As::Session(sign_in(&f.open_db(), T0));
    Api { f, router, cookie }
}

impl Api {
    async fn start(&self, body: &Value) -> crate::tests::api_support::Answer {
        send(
            &self.router,
            Method::POST,
            PATH,
            &self.cookie,
            Some(&body.to_string()),
        )
        .await
    }
}

#[tokio::test]
async fn a_ticket_from_a_message_follows_the_ticket_its_session_holds_and_quotes_the_message() {
    let a = api();
    tickets::add(
        &a.f.open_db(),
        KEY,
        &NewTicket {
            slug: "fix-x",
            title: "Fix x",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let answer = a.start(&message("Fold the guard")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let out = answer.json();
    assert_eq!(out["subject"]["slug"], "fold-the-guard");
    assert!(!out["session"].as_str().unwrap().is_empty(), "{out}");
    let body = out["subject"]["body"].as_str().unwrap();
    assert!(body.starts_with("# Fold the guard\n\n> **Ann**, 2027-01-15T08:00:00.123Z:\n>\n> Fold the guard into one pass.\n>\n> It reads twice now.\n"), "{body}");
    assert!(body.contains("## Context"), "{body}");
    assert!(
        body.contains("- Source session: `Ann`, message `assistant:7`"),
        "{body}"
    );
    assert!(body.contains("- Follows ticket: `fix-x`"), "{body}");
    let waiting: String =
        a.f.open_db()
            .conn()
            .query_row(
                "SELECT pending_brief FROM subjects WHERE workspace=? AND slug=?",
                [KEY, "fold-the-guard"],
                |r| r.get(0),
            )
            .unwrap();
    assert!(waiting.contains("Handoff from `fix-x`"), "{waiting}");
    let audit = audit_rows(&a.f.open_db());
    assert_eq!(audit[0].1, "tickets.from_message");
}

#[tokio::test]
async fn a_derived_slug_is_made_unique() {
    let a = api();
    for expected in ["same-title", "same-title-2", "same-title-3"] {
        let answer = a.start(&message("Same title")).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        assert_eq!(answer.json()["subject"]["slug"], expected);
    }
}

#[tokio::test]
async fn an_empty_title_or_the_bearer_is_refused() {
    let a = api();
    let answer = a.start(&message("   ")).await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert!(answer.error().contains("title"), "{}", answer.text);
    let answer = send(
        &a.router,
        Method::POST,
        PATH,
        &As::Bearer,
        Some(&message("A title").to_string()),
    )
    .await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert_eq!(tickets::list(&a.f.open_db(), KEY).unwrap().len(), 0);
}
