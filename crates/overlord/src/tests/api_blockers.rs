//! The Blockers list in the snapshot and the user's routes that end a card or a link.

use std::sync::Arc;

use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_db::Db;
use serde_json::{Value, json};

use super::api_support::{
    self, As, Fixture, KEY, Session, T0, TOKEN, app, get, post, send, sign_in,
};
use crate::api::ApiDeps;
use crate::store::blockers::{self, BlockerKind, NewBlocker};
use crate::store::task_deps;
use crate::store::tickets::{self, NewTicket};

const P: &str = "project=%2Ftest%2Fworkspace";
const NOW: f64 = T0 + 10.0;

struct T {
    app: Router,
    db: Db,
    session: Session,
}

impl T {
    fn new() -> T {
        let f = Fixture::new();
        let swarm = f.swarm(NOW);
        let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
        let mut deps = ApiDeps::new(swarm, Arc::new(f.rpc.clone()), TOKEN, nodes);
        deps.web = Some(Fixture::web());
        let db = f.open_db();
        let session = sign_in(&db, NOW);
        for slug in ["s1", "s2"] {
            tickets::add(
                &db,
                KEY,
                &NewTicket {
                    slug,
                    title: slug,
                    session: Some("Ann"),
                    ..NewTicket::default()
                },
                T0,
            )
            .unwrap();
        }
        T {
            app: app(deps),
            db,
            session,
        }
    }

    async fn snapshot(&self) -> Value {
        let res = get(&self.app, &format!("/api/snapshot?{P}")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.json()
    }

    async fn as_user(&self, path: &str, body: &Value) -> api_support::Answer {
        send(
            &self.app,
            Method::POST,
            &format!("/api{path}"),
            &As::Session(self.session.clone()),
            Some(&body.to_string()),
        )
        .await
    }

    fn card(&self, kind: BlockerKind, name: &str, raised_by: &str) -> i64 {
        blockers::raise(
            &self.db,
            KEY,
            &NewBlocker {
                slug: "s1",
                kind,
                name,
                target: None,
                prose: "Waits for the checks.",
                detail: None,
                owner: None,
                raised_by,
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap()
        .0
    }
}

#[tokio::test]
async fn the_snapshot_carries_each_open_card_and_each_open_link_oldest_first() {
    let t = T::new();
    assert_eq!(t.snapshot().await["blockers"], json!([]));
    t.card(BlockerKind::Wait, "pr-checks-done", "Ann");
    task_deps::declare(&t.db, KEY, "s1", "s2", "s2 ships the API", "Ann", T0 + 1.0).unwrap();
    t.card(BlockerKind::BrokenAgent, "undeclared-stop", "overlord");
    let snap = t.snapshot().await;
    let list = snap["blockers"].as_array().unwrap();
    let seen: Vec<(&str, &str, &str, &str)> = list
        .iter()
        .map(|b| {
            (
                b["id"].as_str().unwrap(),
                b["kind"].as_str().unwrap(),
                b["tone"].as_str().unwrap(),
                b["name"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("B1", "wait", "info", "wait-pr-checks-done"),
            ("B2", "broken-agent", "danger", "undeclared-stop"),
            ("D:s1:s2", "wait-task", "info", "wait-task"),
        ]
    );
    assert_eq!(list[0]["session"], "Ann");
    assert_eq!(list[2]["prose"], "Waits on s2: s2 ships the API");
    assert_eq!(list[2]["target"], "s2");
    assert!(
        list[0]["raised"]
            .as_str()
            .unwrap()
            .starts_with("2027-01-15")
    );
}

#[tokio::test]
async fn the_user_clears_a_card_once_and_a_bearer_or_unknown_card_is_refused() {
    let t = T::new();
    let id = t.card(BlockerKind::BrokenInfra, "pane-gone", "overlord");
    let path = format!("/blockers/{id}/clear?{P}");
    let refused = post(&t.app, &format!("/api{path}"), &json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(
        blockers::get(&t.db, KEY, id)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );

    let cleared = t.as_user(&path, &json!({})).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text);
    assert_eq!(
        cleared.json(),
        json!({ "id": format!("B{id}"), "cleared": true })
    );
    let row = blockers::get(&t.db, KEY, id).unwrap().unwrap();
    assert_eq!(
        (row.cleared_by.as_deref(), row.outcome.as_deref()),
        (Some("user"), Some("cleared"))
    );
    assert_eq!(t.snapshot().await["blockers"], json!([]));

    let again = t.as_user(&path, &json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
    let missing = t
        .as_user(&format!("/blockers/99/clear?{P}"), &json!({}))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
}

#[tokio::test]
async fn the_user_clears_a_task_link_and_it_resolves_by_the_user() {
    let t = T::new();
    task_deps::declare(&t.db, KEY, "s1", "s2", "x", "Ann", T0).unwrap();
    let body = json!({ "slug": "s1", "on_slug": "s2" });
    let path = format!("/task-deps/clear?{P}");
    let refused = post(&t.app, &format!("/api{path}"), &body).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(task_deps::open_all(&t.db, KEY).unwrap().len(), 1);

    let cleared = t.as_user(&path, &body).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text);
    assert_eq!(cleared.json(), json!({ "id": "D:s1:s2", "cleared": true }));
    assert_eq!(task_deps::open_all(&t.db, KEY).unwrap().len(), 0);
    assert_eq!(t.snapshot().await["blockers"], json!([]));
    let again = t.as_user(&path, &body).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
}
