//! The Blockers list in the snapshot and the user's routes that end a card or a link.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::state::iso_millis;
use overlord_db::Db;
use serde_json::{Value, json};

use super::api_support::{
    self, As, Fixture, KEY, Session, T0, TOKEN, app, get, post, send, sign_in,
};
use crate::api::ApiDeps;
use crate::processes::tree::NoTrees;
use crate::store::blockers::{self, BlockerKind, NewBlocker};
use crate::store::sessions::set_session_file;
use crate::store::task_deps;
use crate::store::tickets::{self, NewTicket};
use crate::supervisor::pass::{INCIDENT_WINDOW, PassDeps, StagnationSeams, pass_workspace};
use crate::supervisor::stalls::{DeadSeen, FakeRelaunch, StallSeams};

const P: &str = "project=%2Ftest%2Fworkspace";
const NOW: f64 = T0 + 10.0;

struct T {
    app: Router,
    db: Db,
    session: Session,
    fixture: Fixture,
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
            fixture: f,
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

    async fn pass(&self, now: f64) {
        let db = Mutex::new(self.fixture.open_db());
        pass_workspace(&PassDeps {
            db: &db,
            key: KEY,
            now,
            notify: &crate::tests::notice_support::Told::default(),
            window: INCIDENT_WINDOW,
            rpc: &self.fixture.rpc,
            stagnation: StagnationSeams {
                processes: None,
                trees: &NoTrees,
                exec: &overlord_core::FakeExec::new(),
            },
            stalls: StallSeams {
                relaunch: &FakeRelaunch::default(),
                dead: &DeadSeen::default(),
            },
        })
        .await
        .unwrap();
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
            ("B3", "broken-agent", "danger", "undeclared-stop"),
            ("B2", "wait-task", "info", "wait-task"),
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
async fn panel_clear_ends_only_the_exact_refusal_across_supervisor_passes() {
    let t = T::new();
    let transcript = t.fixture.world.state_dir().join("refusal.jsonl");
    set_session_file(&t.db, KEY, "Bob", transcript.to_str()).unwrap();
    tickets::add(
        &t.db,
        KEY,
        &NewTicket {
            slug: "refused",
            session: Some("Bob"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let wait = blockers::raise(
        &t.db,
        KEY,
        &NewBlocker {
            slug: "s1",
            kind: BlockerKind::Wait,
            name: "node-online",
            target: Some("synthetic-node"),
            prose: "Waits for the test node.",
            detail: None,
            owner: None,
            raised_by: "Bob",
            next_ts: None,
            every_s: None,
        },
        T0,
    )
    .unwrap()
    .0;
    let refusal = |id, ts| {
        json!({
            "type": "message", "id": id, "timestamp": iso_millis(ts).unwrap(),
            "message": {
                "role": "assistant", "provider": "synthetic", "model": "example",
                "stopReason": "error", "errorMessage": "Refusal (synthetic)"
            }
        })
    };
    let first = refusal("refusal-1", T0 + 1.0);
    std::fs::write(&transcript, format!("{first}\n")).unwrap();
    t.pass(T0 + 2.0).await;

    let open_refusal = |snapshot: Value| {
        snapshot["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|card| card["name"] == "provider-refusal")
            .cloned()
    };
    let card = open_refusal(t.snapshot().await).expect("a broken-agent card");
    assert_eq!(card["kind"], "broken-agent");
    let id = card["id"].as_str().unwrap()[1..].parse::<i64>().unwrap();
    let path = format!("/api/blockers/{id}/clear?{P}");

    for (who, status) in [
        (As::Nobody, StatusCode::UNAUTHORIZED),
        (As::Bearer, StatusCode::CONFLICT),
        (
            As::Session(Session {
                csrf: String::new(),
                ..t.session.clone()
            }),
            StatusCode::FORBIDDEN,
        ),
    ] {
        assert_eq!(
            send(&t.app, Method::POST, &path, &who, None).await.status,
            status
        );
    }
    assert!(
        blockers::get(&t.db, KEY, id)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );

    let signed_in = As::Session(t.session.clone());
    let cleared = send(&t.app, Method::POST, &path, &signed_in, None).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text);
    assert_eq!(cleared.json(), json!({ "id": card["id"], "cleared": true }));
    assert_eq!(
        blockers::get(&t.db, KEY, id).unwrap().unwrap().cleared_ts,
        Some(NOW)
    );
    assert!(open_refusal(t.snapshot().await).is_none());
    t.pass(T0 + 11.0).await;
    let reloaded = send(
        &t.app,
        Method::GET,
        &format!("/api/snapshot?{P}"),
        &signed_in,
        None,
    )
    .await;
    assert!(
        open_refusal(reloaded.json()).is_none(),
        "the supervisor recreated the exact refusal after a successful panel Clear"
    );

    let model_change = json!({"type": "model_change", "timestamp": iso_millis(T0 + 12.0).unwrap()});
    let success = json!({
        "type": "message", "timestamp": iso_millis(T0 + 13.0).unwrap(),
        "message": {"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": "Resumed."}]}
    });
    let later = refusal("refusal-2", T0 + 14.0);
    let wake = json!({"type": "custom_message", "timestamp": iso_millis(T0 + 14.5).unwrap()});
    std::fs::write(
        &transcript,
        format!("{first}\n{model_change}\n{success}\n{later}\n{wake}\n"),
    )
    .unwrap();
    t.pass(T0 + 15.0).await;
    let next = open_refusal(t.snapshot().await).expect("the later refusal is still open");
    assert_ne!(next["id"], card["id"]);

    tickets::add(
        &t.db,
        KEY,
        &NewTicket {
            slug: "queued",
            session: Some("Bob"),
            ..NewTicket::default()
        },
        T0 + 16.0,
    )
    .unwrap();
    let next_id = next["id"].as_str().unwrap()[1..].parse::<i64>().unwrap();
    let next_path = format!("/api/blockers/{next_id}/clear?{P}");
    assert_eq!(
        send(&t.app, Method::POST, &next_path, &signed_in, None)
            .await
            .status,
        StatusCode::OK
    );
    tickets::remove_deallocating(&t.db, KEY, "refused", T0 + 17.0).unwrap();
    t.pass(T0 + 18.0).await;
    assert!(
        open_refusal(t.snapshot().await).is_none(),
        "deleting an ended refusal's ticket does not resurrect it on the next ticket"
    );
    assert!(
        blockers::get(&t.db, KEY, wait)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );
}

#[tokio::test]
async fn the_user_clears_a_task_link_by_its_number_and_it_resolves_by_the_user() {
    let t = T::new();
    let dep = task_deps::declare(&t.db, KEY, "s1", "s2", "x", "Ann", T0).unwrap();
    let path = format!("/blockers/{}/clear?{P}", dep.card_id);
    let refused = post(&t.app, &format!("/api{path}"), &json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(task_deps::open_all(&t.db, KEY).unwrap().len(), 1);

    let cleared = t.as_user(&path, &json!({})).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text);
    assert_eq!(
        cleared.json(),
        json!({ "id": format!("B{}", dep.card_id), "cleared": true })
    );
    let row = task_deps::by_card(&t.db, KEY, dep.card_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        (row.resolved_by.as_deref(), row.outcome.as_deref()),
        (Some("user"), Some("cleared"))
    );
    assert_eq!(t.snapshot().await["blockers"], json!([]));
    let again = t.as_user(&path, &json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
}

impl T {
    fn rule_card(&self, rule: &str, call: &str) -> i64 {
        blockers::raise(
            &self.db,
            KEY,
            &NewBlocker {
                slug: "s1",
                kind: BlockerKind::Rule,
                name: rule,
                target: Some(call),
                prose: &format!("Refused by rule {rule}"),
                detail: None,
                owner: None,
                raised_by: "Ann",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap()
        .0
    }

    fn skipped(&self, now: f64) -> (Vec<String>, Vec<crate::guard::rule_grants::OncePass>) {
        crate::guard::rule_grants::skipped_for(&self.db, KEY, Some("Ann"), now).unwrap()
    }
}

#[tokio::test]
async fn the_user_allows_a_refused_call_once_and_only_from_the_panel() {
    let t = T::new();
    let id = t.rule_card("opaque-script", "./run.sh");
    let path = format!("/blockers/{id}/allow?{P}");
    let body = json!({ "scope": "once" });
    let refused = post(&t.app, &format!("/api{path}"), &body).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(t.skipped(NOW), (Vec::new(), Vec::new()));

    let allowed = t.as_user(&path, &body).await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
    let answer = allowed.json();
    assert_eq!(answer["grant"]["scope"], "once");
    assert_eq!(answer["grant"]["call"], "./run.sh");
    assert_eq!(answer["rule_on"], true);
    let (off, once) = t.skipped(NOW);
    assert_eq!(off, Vec::<String>::new());
    assert_eq!(once.len(), 1);
    assert_eq!(
        (once[0].rule.as_str(), once[0].call.as_str()),
        ("opaque-script", "./run.sh")
    );
    let card = &t.snapshot().await["blockers"][0];
    assert_eq!(card["rule"]["setting"], "guard.rule.opaque-script");
    assert_eq!(card["rule"]["grants"][0]["scope"], "once");

    assert!(
        crate::guard::rule_grants::spend_once(&t.db, KEY, "Ann", "opaque-script", "./run.sh", NOW)
            .unwrap()
    );
    assert_eq!(t.skipped(NOW).1, Vec::new());
}

#[tokio::test]
async fn a_thirty_minute_pass_lapses_and_a_revoked_one_ends_at_once() {
    let t = T::new();
    let id = t.rule_card("kill-pattern", "pkill node");
    let allowed = t
        .as_user(
            &format!("/blockers/{id}/allow?{P}"),
            &json!({ "scope": "minutes" }),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
    assert_eq!(t.skipped(NOW + 60.0).0, vec!["kill-pattern".to_owned()]);
    assert_eq!(t.skipped(NOW + 31.0 * 60.0).0, Vec::<String>::new());

    let grant = allowed.json()["grant"]["id"].as_i64().unwrap();
    let listed = get(&t.app, &format!("/api/guard-grants?{P}")).await;
    assert_eq!(listed.json()[0]["id"], grant);
    let bearer = post(
        &t.app,
        &format!("/api/guard-grants/{grant}/revoke?{P}"),
        &json!({}),
    )
    .await;
    assert_eq!(bearer.status, StatusCode::CONFLICT, "{}", bearer.text);
    let revoked = t
        .as_user(&format!("/guard-grants/{grant}/revoke?{P}"), &json!({}))
        .await;
    assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.text);
    assert_eq!(t.skipped(NOW + 60.0).0, Vec::<String>::new());
    let again = t
        .as_user(&format!("/guard-grants/{grant}/revoke?{P}"), &json!({}))
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
}

#[tokio::test]
async fn private_restore_store_refusals_remain_visible_without_allow_controls() {
    let t = T::new();
    let id = t.rule_card("session-host-reach", "session-host.json");

    let snapshot = t.snapshot().await;
    let card = &snapshot["blockers"][0];
    assert_eq!(card["id"], format!("B{id}"));
    assert_eq!(card["kind"], "rule");
    assert_eq!(card["clears"]["kind"], "moved-on");
    assert_eq!(card.get("rule"), Some(&Value::Null));
}

#[tokio::test]
async fn private_restore_store_refusals_reject_every_allow_scope() {
    use overlord_core::guard::Rule;

    use crate::guard::rule_grants::{live, switched_on};

    let t = T::new();
    let id = t.rule_card("session-host-reach", "session-host.json");
    let path = format!("/blockers/{id}/allow?{P}");

    for scope in ["once", "minutes", "session", "forever"] {
        let refused = t.as_user(&path, &json!({ "scope": scope })).await;
        assert_eq!(
            refused.status,
            StatusCode::CONFLICT,
            "{scope}: {}",
            refused.text
        );
        assert!(live(&t.db, KEY, None, NOW).unwrap().is_empty(), "{scope}");
        assert!(
            switched_on(&t.db, KEY, Rule::SessionHostReach).unwrap(),
            "{scope}"
        );
    }
    assert_eq!(t.snapshot().await["blockers"][0]["id"], format!("B{id}"));
}

#[tokio::test]
async fn allow_forever_switches_the_rule_off_for_every_session_and_a_non_rule_card_is_refused() {
    let t = T::new();
    let id = t.rule_card("session-host-reach", "cat /tmp/session-host.json");
    let allowed = t
        .as_user(
            &format!("/blockers/{id}/allow?{P}"),
            &json!({ "scope": "forever" }),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
    assert_eq!(allowed.json()["grant"], Value::Null);
    assert_eq!(allowed.json()["rule_on"], false);
    let skipped = crate::guard::rule_grants::skipped_for(&t.db, KEY, Some("Bob"), NOW).unwrap();
    assert_eq!(skipped.0, vec!["session-host-reach".to_owned()]);
    let snapshot = t.snapshot().await;
    let rule = &snapshot["blockers"][0]["rule"];
    assert_eq!(rule["setting"], "guard.rule.session-host-reach");
    assert_eq!(rule["on"], false);

    let wait = t.card(BlockerKind::Wait, "pr-checks-done", "Ann");
    let refused = t
        .as_user(
            &format!("/blockers/{wait}/allow?{P}"),
            &json!({ "scope": "once" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
}
