//! The agent's commands over the API, in-process, against
//! the fake session host (TS ran a real supervisor on the fake the agent; here the host's `the agent` answers are
//! scripted and its calls recorded, so each case checks what the route asked of the child and what it answered).
//!
//! Left out: commands.test.ts's three `POST /prompt` and body-cap cases (the `actions` group's routes and the gate's
//! caps, ported with them), and `RpcClient.command`'s timeouts (the rpc client's, not the API's).

use crate::tests::api_support;

use std::path::Path;

use crate::store::sessions::{NewSession, add_worker, session_load};
use api_support::{As, FakeBackend, Fixture, KEY, T0, app, get, post, running, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const WORKER: &str = "Cid";

/// The fixture with `WORKER` added and running (home `cwd`), the app with a web session, and the user's session.
fn world(cwd: Option<&Path>) -> (Fixture, Router, As) {
    let f = Fixture::new();
    let db = f.open_db();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: WORKER,
            pane: None,
            home: None,
            brief: None,
            model: None,
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let mut status = running("/nowhere/session.jsonl");
    status.session = None;
    status.cwd = cwd.map(|p| p.to_string_lossy().into_owned());
    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert(WORKER.to_owned(), Some(status));
    let mut deps = f.deps_at(T0 + 1.0);
    deps.web = Some(Fixture::web());
    let session = sign_in(&db, T0 + 1.0);
    (f, app(deps), As::Session(session))
}

fn script(rpc: &FakeBackend, answers: &[(&str, Value)]) {
    let mut s = rpc.0.lock().unwrap();
    for (ty, answer) in answers {
        s.commands.insert((*ty).to_owned(), answer.clone());
    }
}

/// The agent commands the host was sent, in order.
fn commands_sent(rpc: &FakeBackend) -> Vec<Value> {
    rpc.calls()
        .into_iter()
        .filter(|c| c[0] == "command")
        .map(|c| c[2].clone())
        .collect()
}

async fn post_as(api: &Router, path: &str, body: &Value, who: &As) -> api_support::Answer {
    send(api, Method::POST, path, who, Some(&body.to_string())).await
}

#[tokio::test]
async fn composer_prediction_sends_a_stock_omp_nothing_and_a_fork_its_three_commands() {
    let (f, api, user) = world(None);
    let path = format!("/api/sessions/{WORKER}/composer-prediction");
    let stock = post_as(&api, &path, &json!({ "event": "subscribe" }), &user).await;
    assert_eq!(stock.json(), json!({ "supported": false, "choices": null }));
    let shown_to_stock = post_as(&api, &path, &json!({ "event": "shown" }), &user).await;
    assert_eq!(shown_to_stock.json()["supported"], json!(false));
    assert_eq!(commands_sent(&f.rpc), Vec::<Value>::new());
    assert_eq!(api_support::audit_rows(&f.open_db()).len(), 0);

    f.rpc
        .0
        .lock()
        .unwrap()
        .children
        .get_mut(WORKER)
        .unwrap()
        .as_mut()
        .unwrap()
        .composer_predictions = true;
    script(
        &f.rpc,
        &[
            (
                "get_composer_prediction",
                json!({ "choices": ["run the tests", "show the diff"] }),
            ),
            ("composer_prediction_shown", Value::Null),
            ("composer_prediction_accepted", Value::Null),
        ],
    );
    let offer = post_as(&api, &path, &json!({ "event": "subscribe" }), &user).await;
    assert_eq!(
        offer.json(),
        json!({ "supported": true, "choices": ["run the tests", "show the diff"] })
    );
    let shown = post_as(&api, &path, &json!({ "event": "shown" }), &user).await;
    assert_eq!(shown.json(), json!({ "supported": true, "choices": null }));
    assert_eq!(api_support::audit_rows(&f.open_db()).len(), 0);
    let accepted = post_as(
        &api,
        &path,
        &json!({ "event": "accepted", "rank": 1 }),
        &user,
    )
    .await;
    assert_eq!(accepted.json()["supported"], json!(true));
    let rows = api_support::audit_rows(&f.open_db());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1, "session.composer-prediction");
    assert_eq!(rows[0].2.as_deref(), Some(WORKER));
    assert_eq!(rows[0].3, "ok");
    assert_eq!(
        commands_sent(&f.rpc),
        [
            json!({ "type": "get_composer_prediction" }),
            json!({ "type": "composer_prediction_shown" }),
            json!({ "type": "composer_prediction_accepted", "rank": 1 }),
        ]
    );

    let no_rank = post_as(&api, &path, &json!({ "event": "accepted" }), &user).await;
    assert_eq!(no_rank.status, StatusCode::BAD_REQUEST);
    let far_rank = post_as(
        &api,
        &path,
        &json!({ "event": "accepted", "rank": 4 }),
        &user,
    )
    .await;
    assert_eq!(far_rank.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn each_route_answers_the_childs_data() {
    let (f, api, user) = world(None);
    let picker = json!({
        "recent": 0,
        "rows": [{ "current": true, "id": "one", "name": "Fake One", "provider": "fake", "thinkingLevel": "off" }],
        "total": 1,
    });
    script(
        &f.rpc,
        &[
            ("get_model_picker", picker.clone()),
            (
                "get_available_thinking_levels",
                json!({ "levels": ["off", "low", "high"] }),
            ),
            (
                "get_state",
                json!({ "thinkingLevel": "off", "model": { "provider": "fake", "id": "one", "name": "Fake One" } }),
            ),
            ("set_thinking_level", Value::Null),
            ("compact", compaction()),
            (
                "get_available_commands",
                json!({ "commands": [{ "name": "compact" }, { "name": "tree" }] }),
            ),
            ("get_entries", json!({ "entries": [], "leafId": null })),
            ("navigate_tree", json!({ "cancelled": false })),
        ],
    );
    let models = get(
        &api,
        &format!("/api/sessions/{WORKER}/models?query=fa&limit=3"),
    )
    .await;
    assert_eq!(models.json(), picker);
    assert_eq!(
        commands_sent(&f.rpc).last().unwrap(),
        &json!({ "type": "get_model_picker", "query": "fa", "limit": 3 })
    );
    let thinking = get(&api, &format!("/api/sessions/{WORKER}/thinking")).await;
    assert_eq!(
        thinking.json(),
        json!({ "current": "off", "levels": ["off", "low", "high"], "model": { "name": "Fake One", "ref": "fake/one" } })
    );
    // An older node acknowledges the mutation without reporting state. The API reads back what it actually applied.
    script(
        &f.rpc,
        &[(
            "get_state",
            json!({
                "thinkingLevel": "medium",
                "model": { "provider": "openai-codex", "id": "gpt-6.2-sol" }
            }),
        )],
    );
    let set = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/thinking"),
        &json!({ "level": "high" }),
        &user,
    )
    .await;
    assert_eq!(set.json(), json!({ "session": WORKER, "level": "medium" }));
    assert!(commands_sent(&f.rpc).ends_with(&[
        json!({ "type": "set_thinking_level", "level": "high" }),
        json!({ "type": "get_state" }),
    ]));
    assert_eq!(
        crate::store::sessions::recorded_model(&f.open_db(), KEY, WORKER)
            .unwrap()
            .as_deref(),
        Some("openai-codex/gpt-6.2-sol:medium")
    );
    script(
        &f.rpc,
        &[(
            "get_state",
            json!({
                "thinkingLevel": "medium",
                "configuredThinkingLevel": "auto",
                "model": { "provider": "openai-codex", "id": "gpt-6.2-sol" }
            }),
        )],
    );
    let auto = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/thinking"),
        &json!({ "level": "auto" }),
        &user,
    )
    .await;
    assert_eq!(auto.status, StatusCode::OK, "{}", auto.text);
    let row = crate::store::sessions::read_session(&f.open_db(), KEY, WORKER)
        .unwrap()
        .unwrap();
    assert_eq!(row.model.as_deref(), Some("openai-codex/gpt-6.2-sol"));
    assert_eq!(row.model_effort.as_deref(), Some("auto"));
    let compact = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/compact"),
        &json!({}),
        &user,
    )
    .await;
    assert_eq!(compact.json(), compaction());
    let commands = get(&api, &format!("/api/sessions/{WORKER}/commands")).await;
    let listed = commands.json();
    let names: Vec<&str> = listed["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"compact"));
    let tree = get(&api, &format!("/api/sessions/{WORKER}/tree")).await;
    assert_eq!(tree.json(), json!({ "leafId": null, "nodes": [] }));
    let navigated = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/tree/navigate"),
        &json!({ "entryId": "e1" }),
        &user,
    )
    .await;
    assert_eq!(navigated.json(), json!({ "cancelled": false }));
    assert_eq!(
        commands_sent(&f.rpc).last().unwrap(),
        &json!({ "type": "navigate_tree", "entryId": "e1" })
    );
    assert_eq!(
        get(&api, "/api/sessions/Nobody/tree").await.status,
        StatusCode::NOT_FOUND
    );
    let huge = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/thinking"),
        &json!({ "level": "huge" }),
        &user,
    )
    .await;
    assert_eq!(huge.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_state_that_does_not_fit_reads_null_and_levels_that_do_not_are_refused() {
    let (f, api, _) = world(None);
    script(
        &f.rpc,
        &[
            (
                "get_available_thinking_levels",
                json!({ "levels": ["off"] }),
            ),
            ("get_state", json!({ "model": null })),
        ],
    );
    let thinking = get(&api, &format!("/api/sessions/{WORKER}/thinking")).await;
    assert_eq!(
        thinking.json(),
        json!({ "current": null, "levels": ["off"], "model": null })
    );
    script(
        &f.rpc,
        &[("get_available_thinking_levels", json!({ "levels": [1] }))],
    );
    let refused = get(&api, &format!("/api/sessions/{WORKER}/thinking")).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(
        refused.error(),
        "rpc Cid: get_available_thinking_levels answered no levels"
    );
}

#[tokio::test]
async fn sets_the_thinking_level_compacts_and_moves_the_leaf_for_a_session_only() {
    let (f, api, user) = world(None);
    script(
        &f.rpc,
        &[(
            "set_thinking_level",
            json!({
                "thinkingLevel": "low",
                "model": { "provider": "openai-codex", "id": "gpt-6.2-sol" }
            }),
        )],
    );
    for (path, body) in [
        ("thinking", json!({ "level": "low" })),
        ("compact", json!({})),
        ("tree/navigate", json!({ "entryId": "e1" })),
    ] {
        let refused = post(&api, &format!("/api/sessions/{WORKER}/{path}"), &body).await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        assert!(
            refused.text.contains("no CLI verb does"),
            "{}",
            refused.text
        );
    }
    assert_eq!(commands_sent(&f.rpc), Vec::<Value>::new());
    let ok = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/thinking"),
        &json!({ "level": "low" }),
        &user,
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(
        commands_sent(&f.rpc),
        [json!({"type": "set_thinking_level", "level": "low"})]
    );
    let rows = api_support::audit_rows(&f.open_db());
    assert_eq!(
        rows[0],
        (
            Some("web:user".to_owned()),
            "session.thinking".to_owned(),
            Some(WORKER.to_owned()),
            "ok".to_owned(),
            Some("low".to_owned())
        )
    );
    assert_eq!(rows[1].1, "session.tree.navigate");
    assert_eq!(rows[1].3, "refused");
}

#[tokio::test]
async fn post_new_starts_a_new_conversation_and_records_its_file_for_a_restart() {
    let (f, api, user) = world(None);
    let path = format!("/api/sessions/{WORKER}/new");
    let db = f.open_db();
    crate::store::sessions::set_session_file(&db, KEY, WORKER, Some("/s/old.jsonl")).unwrap();
    f.rpc.0.lock().unwrap().fresh = Some("/s/new.jsonl".to_owned());

    let bearer = post(&api, &path, &json!({})).await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    assert!(bearer.text.contains("no CLI verb does"), "{}", bearer.text);
    assert!(!f.rpc.calls().iter().any(|c| c[0] == "fresh_session"));

    let ok = post_as(&api, &path, &json!({}), &user).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(
        ok.json(),
        json!({ "session": WORKER, "sessionFile": "/s/new.jsonl" })
    );
    assert!(f.rpc.calls().contains(&json!(["fresh_session", WORKER])));
    assert_eq!(
        crate::store::sessions::session_file_of(&db, KEY, WORKER).unwrap(),
        Some("/s/new.jsonl".to_owned())
    );
    let rows = api_support::audit_rows(&db);
    assert_eq!(rows[0].1, "session.new");
    assert_eq!(rows[0].2.as_deref(), Some(WORKER));
    assert_eq!(rows[0].3, "ok");
}

#[tokio::test]
async fn post_new_refused_by_the_agent_keeps_the_recorded_session_file() {
    let (f, api, user) = world(None);
    let db = f.open_db();
    crate::store::sessions::set_session_file(&db, KEY, WORKER, Some("/s/old.jsonl")).unwrap();
    f.rpc
        .0
        .lock()
        .unwrap()
        .refuse
        .insert("fresh_session".to_owned(), "rpc Cid: mid-turn".to_owned());
    let refused = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/new"),
        &json!({}),
        &user,
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.error(), "rpc Cid: mid-turn");
    assert_eq!(
        crate::store::sessions::session_file_of(&db, KEY, WORKER).unwrap(),
        Some("/s/old.jsonl".to_owned())
    );
    let nobody = post_as(&api, "/api/sessions/Nobody/new", &json!({}), &user).await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn setup_accepts_native_omp_models_without_mimic_but_not_a_stale_mimic_listing() {
    use crate::api::setup::{CatalogFn, CheckId, preflight};
    use crate::catalog::CatalogEntry;
    use crate::mimic::state::Standing;
    use std::sync::Arc;

    let fixture = Fixture::new();
    let deps = fixture.deps();
    for native in [true, false] {
        let catalog: CatalogFn = Arc::new(move || {
            Box::pin(async move {
                let mut entries = vec![CatalogEntry::new("mimic", "stale")];
                if native {
                    entries.push(CatalogEntry::new("openai-codex", "gpt-6.2-sol"));
                }
                Ok(entries)
            })
        });
        let result = preflight(&deps, Some(&catalog)).await;
        let models = result
            .checks
            .iter()
            .find(|check| check.id == CheckId::Models)
            .unwrap();
        assert_eq!(result.mimic, Standing::Unconfigured);
        assert_eq!(models.ok, native);
        if native {
            assert_eq!(models.detail, "1 models");
        }
    }
}

#[tokio::test]
async fn setup_only_opens_a_workspace_on_an_exact_supported_provider_and_effort() {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("models.json");
    std::fs::write(
        &catalog,
        r#"{"models":[
            {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]},
            {"provider":"openrouter","id":"other/gpt-6.2-sol"},
            {"provider":"openrouter","id":"native/model","thinking":["high"]},
            {"provider":"openrouter","id":"native/model:high"}
        ],"efforts":{
            "openai-codex/gpt-6.2-sol":["persistent"],
            "openrouter/other/gpt-6.2-sol":[],
            "openrouter/native/model":["high"],
            "openrouter/native/model:high":[]
        }}"#,
    )
    .unwrap();
    f.env = f
        .env
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
    let mut deps = f.deps_at(T0 + 1.0);
    deps.web = Some(Fixture::web());
    let user = As::Session(sign_in(&f.open_db(), T0 + 1.0));
    let api = app(deps);
    let path = "/api/workspaces?project=%2Ftest%2Fnative";
    for invalid in ["other/gpt-6.2-sol", "openai-codex/gpt-6.2-sol:high"] {
        let response = post_as(
            &api,
            path,
            &json!({ "name": "Native", "model": invalid }),
            &user,
        )
        .await;
        assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text);
    }
    assert_eq!(f.rpc.calls(), Vec::<Value>::new());
    assert!(crate::store::workspaces::assert_workspace(&f.open_db(), "/test/native").is_err());

    let selector = "openai-codex/gpt-6.2-sol:persistent";
    let response = post_as(
        &api,
        path,
        &json!({ "name": "Native", "model": selector }),
        &user,
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    let calls = f.rpc.calls();
    let launch = calls.iter().find(|call| call[0] == "start").unwrap();
    assert_eq!(launch[1]["model"], "openai-codex/gpt-6.2-sol");
    assert_eq!(launch[1]["thinking"], "persistent");
    assert_eq!(
        crate::store::workspaces::read_workspace(&f.open_db(), "/test/native")
            .unwrap()
            .model
            .as_deref(),
        Some(selector),
    );

    let literal = "openrouter/native/model:high";
    let response = post_as(
        &api,
        "/api/workspaces?project=%2Ftest%2Fliteral",
        &json!({ "name": "Literal", "model": literal }),
        &user,
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    assert!(f.rpc.calls().iter().any(|call| call[0] == "start"
        && call[1]["model"] == literal
        && call[1]["thinking"].is_null()));
    let lead = crate::role_models::read_role_model(
        &f.open_db(),
        "/test/literal",
        crate::profile::Profile::Lead,
    )
    .unwrap();
    assert_eq!(lead.model.as_deref(), Some(literal));
    assert_eq!(lead.effort, None);

    let base = "openrouter/native/model";
    let response = post_as(
        &api,
        "/api/workspaces?project=%2Ftest%2FExplicit",
        &json!({ "name": "Explicit", "model": base, "modelEffort": "high" }),
        &user,
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    assert!(f.rpc.calls().iter().any(|call| call[0] == "start"
        && call[1]["model"] == base
        && call[1]["thinking"] == "high"));

    std::fs::write(
        catalog,
        r#"{"models":[{"provider":"openrouter","id":"native/model","thinking":["high"]}],
            "efforts":{"openrouter/native/model":["high"]}}"#,
    )
    .unwrap();
    let inherited = crate::role_models::RoleLaunch::read(
        &f.open_db(),
        "/test/literal",
        crate::profile::Profile::Worker,
    )
    .unwrap();
    let refusal = inherited.launch_with_provenance(&f.env).await.unwrap_err();
    assert!(refusal.message().contains(literal), "{refusal}");

    let before = f.rpc.calls();
    let response = post_as(
        &api,
        "/api/workspaces?project=%2Ftest%2FDisappeared",
        &json!({ "name": "Disappeared", "model": literal, "modelEffort": null }),
        &user,
    )
    .await;
    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text);
    assert_eq!(f.rpc.calls(), before);
}

#[tokio::test]
async fn post_model_switches_the_child_in_place_and_records_the_model_on_the_sessions_row() {
    let (f, api, _) = world(None);
    script(
        &f.rpc,
        &[(
            "get_model_picker",
            json!({
                "rows": [{
                    "id": "one", "provider": "fake", "role": "smol", "thinkingLevel": "persistent",
                }],
                "recent": 0, "total": 1
            }),
        )],
    );
    let res = post(
        &api,
        &format!("/api/sessions/{WORKER}/model"),
        &json!({ "modelId": "one", "provider": "fake", "role": "smol", "thinkingLevel": "persistent" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({ "session": WORKER, "model": "fake/one:persistent" })
    );
    assert!(f.rpc.calls().contains(&json!([
        "set_model",
        WORKER,
        "fake/one",
        "persistent",
        "smol"
    ])));
    let db = f.open_db();
    let session = session_load(&db, KEY, WORKER, T0 + 1.0).unwrap();
    assert_eq!(session.model.as_deref(), Some("fake/one"));
    assert_eq!(session.model_effort.as_deref(), Some("persistent"));
    let rows = api_support::audit_rows(&db);
    assert_eq!(rows[0].1, "session.model");
    assert_eq!(rows[0].4.as_deref(), Some("fake/one:persistent"));
}

#[tokio::test]
async fn a_switch_records_the_configured_pair_omp_actually_applied() {
    use crate::session_files::session::SessionModel;

    let (f, api, _) = world(None);
    f.rpc.0.lock().unwrap().applied_model = Some(SessionModel {
        model: "fake/two".to_owned(),
        thinking: Some("high".to_owned()),
    });
    let res = post(
        &api,
        &format!("/api/sessions/{WORKER}/model"),
        &json!({ "modelId": "two", "provider": "fake" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json()["model"], "fake/two:high");
    let stored = session_load(&f.open_db(), KEY, WORKER, T0 + 1.0).unwrap();
    assert_eq!(stored.model.as_deref(), Some("fake/two"));
    assert_eq!(stored.model_effort.as_deref(), Some("high"));
}

#[tokio::test]
async fn a_quick_role_without_effort_must_still_match_omps_current_role() {
    let (f, api, _) = world(None);
    script(
        &f.rpc,
        &[(
            "get_model_picker",
            json!({
                "rows": [{ "provider": "fake", "id": "replacement", "role": "smol" }],
                "recent": 0, "total": 1
            }),
        )],
    );
    for body in [
        json!({ "modelId": "old", "provider": "fake", "role": "smol" }),
        json!({ "model": "fake/old", "role": "smol" }),
    ] {
        let res = post(&api, &format!("/api/sessions/{WORKER}/model"), &body).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    }
    assert!(f.rpc.calls().iter().all(|call| call[0] != "set_model"));
}

#[tokio::test]
async fn a_whole_model_selector_uses_the_targets_models_and_prefers_literal_ids() {
    let (f, api, _) = world(None);
    script(
        &f.rpc,
        &[(
            "get_model_picker",
            json!({
                "rows": [
                    {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]},
                    {"provider":"openrouter","id":"gpt-6.2-sol","thinking":["high"]},
                    {"provider":"openrouter","id":"other/model","thinking":["high"]},
                    {"provider":"openrouter","id":"other/model:high"}
                ],
                "recent": 0, "total": 4
            }),
        )],
    );
    let path = format!("/api/sessions/{WORKER}/model");
    for invalid in [
        "missing/gpt-6.2-sol:persistent",
        "openai-codex/gpt-6.2-sol:high",
    ] {
        let refused = post(&api, &path, &json!({ "model": invalid })).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }
    for (provider, model, effort) in [
        ("openai-codex", "gpt-6.2-sol", "off"),
        ("openrouter", "other/model:high", "high"),
        ("openrouter", "removed", "high"),
    ] {
        let refused = post(
            &api,
            &path,
            &json!({ "provider": provider, "modelId": model, "thinkingLevel": effort }),
        )
        .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }
    assert!(f.rpc.calls().iter().all(|call| call[0] != "set_model"));
    for (selector, model, effort) in [
        (
            "openai-codex/gpt-6.2-sol:persistent",
            "openai-codex/gpt-6.2-sol",
            Some("persistent"),
        ),
        (
            "openrouter/other/model:high",
            "openrouter/other/model:high",
            None,
        ),
    ] {
        let switched = post(&api, &path, &json!({ "model": selector })).await;
        assert_eq!(switched.status, StatusCode::OK, "{}", switched.text);
        assert!(
            f.rpc
                .calls()
                .contains(&json!(["set_model", WORKER, model, effort, null]))
        );
        let row = crate::store::sessions::read_session(&f.open_db(), KEY, WORKER)
            .unwrap()
            .unwrap();
        assert_eq!(row.model.as_deref(), Some(model));
        assert_eq!(row.model_effort.as_deref(), effort);
    }
    let base_with_effort = post(
        &api,
        &path,
        &json!({
            "provider": "openrouter", "modelId": "other/model", "thinkingLevel": "high"
        }),
    )
    .await;
    assert_eq!(
        base_with_effort.status,
        StatusCode::OK,
        "{}",
        base_with_effort.text
    );
    let row = crate::store::sessions::read_session(&f.open_db(), KEY, WORKER)
        .unwrap()
        .unwrap();
    assert_eq!(row.model.as_deref(), Some("openrouter/other/model"));
    assert_eq!(row.model_effort.as_deref(), Some("high"));
}

#[tokio::test]
async fn post_model_refuses_the_bearer_a_main_session_and_an_unknown_session() {
    let (f, api, _) = world(None);
    let body = json!({ "modelId": "one", "provider": "fake" });
    let main = post(&api, "/api/sessions/Lead/model", &body).await;
    assert_eq!(main.status, StatusCode::FORBIDDEN);
    assert_eq!(
        main.error(),
        "the main session takes prompts from the user's web session only"
    );
    let nobody = post(&api, "/api/sessions/Nobody/model", &body).await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    assert_eq!(nobody.error(), "no session 'Nobody'");
    assert!(!f.rpc.calls().iter().any(|c| c[0] == "set_model"));
}

#[tokio::test]
async fn post_model_refuses_a_selector_without_a_slash_and_a_body_without_model_or_provider() {
    let (f, api, _) = world(None);
    let path = format!("/api/sessions/{WORKER}/model");
    let slashless = post(&api, &path, &json!({ "model": "nope" })).await;
    assert_eq!(slashless.status, StatusCode::CONFLICT);
    assert_eq!(slashless.error(), "model 'nope': expect provider/id");
    let half = post(&api, &path, &json!({ "provider": "fake" })).await;
    assert_eq!(half.status, StatusCode::CONFLICT);
    assert_eq!(
        half.error(),
        "set a `model`, or a `provider` and a `modelId`"
    );
    assert!(!f.rpc.calls().iter().any(|c| c[0] == "set_model"));
}

#[tokio::test]
async fn a_thinking_level_or_model_name_that_is_not_text_blanks_the_whole_state() {
    let (f, api, _) = world(None);
    let path = format!("/api/sessions/{WORKER}/thinking");
    let read = |state: Value| {
        script(
            &f.rpc,
            &[
                (
                    "get_available_thinking_levels",
                    json!({ "levels": ["off"] }),
                ),
                ("get_state", state),
            ],
        );
        let (api, path) = (&api, &path);
        async move { get(api, path).await.json() }
    };
    let model = json!({ "provider": "fake", "id": "one" });
    assert_eq!(
        read(json!({ "thinkingLevel": "high", "model": model })).await,
        json!({ "current": "high", "levels": ["off"], "model": { "name": null, "ref": "fake/one" } })
    );
    let blank = json!({ "current": null, "levels": ["off"], "model": null });
    assert_eq!(
        read(json!({ "thinkingLevel": 3, "model": model })).await,
        blank
    );
    assert_eq!(
        read(json!({ "thinkingLevel": "high", "model": { "provider": "fake", "id": "one", "name": 5 } })).await,
        blank
    );
}

fn home_files(home: &Path) {
    std::fs::create_dir_all(home.join("src")).unwrap();
    std::fs::write(home.join("package.json"), "{}\n").unwrap();
    std::fs::write(home.join("README.md"), "# home\n").unwrap();
    std::fs::write(home.join("src").join("index.ts"), "export {};\n").unwrap();
}

fn files_of(answer: &api_support::Answer) -> Vec<String> {
    answer.json()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_owned())
        .collect()
}

async fn files_at(api: &Router, q: &str) -> Vec<String> {
    files_of(&get(api, &format!("/api/sessions/{WORKER}/files?q={q}")).await)
}

#[tokio::test]
async fn get_files_walks_a_home_outside_git_listing_folders_past_dot_directories_and_node_modules()
{
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    home_files(&home);
    for skipped in [".cache", "node_modules"] {
        std::fs::create_dir_all(home.join(skipped)).unwrap();
        std::fs::write(home.join(skipped).join("x.js"), "").unwrap();
    }
    let deep = home.join("a/b/c/d");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(home.join("a/b/c/near.txt"), "").unwrap();
    std::fs::write(deep.join("far.txt"), "").unwrap();
    let (_f, api, _) = world(Some(&home));
    assert_eq!(
        files_at(&api, "").await,
        ["a/", "src/", "package.json", "README.md"]
    );
    assert_eq!(files_at(&api, "a/").await, ["a/b/"]);
    assert_eq!(files_at(&api, "a/b/c/").await, ["a/b/c/near.txt"]);
    assert_eq!(files_at(&api, "src/in").await, ["src/index.ts"]);
}

// The rewind tree.

/// Turns in the chain: each a user message, an assistant's thinking, words and tool call, its result, a wake.
const TURNS: usize = 400;
/// The turn whose user message has a sibling: the fork.
const FORK: usize = 100;

/// One entry; its timestamp a second per `at` from 2026-11-27, so children order by it.
fn entry(at: usize, fields: Value) -> Value {
    let secs = 1_795_737_600 + i64::try_from(at).unwrap();
    let ts = jiff::Timestamp::from_second(secs).unwrap();
    let mut out = json!({ "timestamp": format!("{}", ts.strftime("%Y-%m-%dT%H:%M:%S.000Z")) });
    let Value::Object(fields) = fields else {
        panic!("an entry's fields are an object");
    };
    for (k, v) in fields {
        out[k] = v;
    }
    out
}

fn message(id: &str, parent: Option<&str>, at: usize, msg: Value) -> Value {
    let mut fields = json!({ "id": id, "parentId": parent, "type": "message" });
    fields["message"] = msg;
    entry(at, fields)
}

/// The written session's lines and the unwritten tail, as the agent would hold them.
fn session() -> (String, Vec<Value>) {
    let mut lines = vec![
        json!({ "title": "", "type": "title", "v": 1 }),
        entry(
            0,
            json!({ "cwd": "/w", "id": "sess", "type": "session", "version": 3 }),
        ),
        entry(
            0,
            json!({ "id": "m0", "model": "x", "parentId": null, "type": "model_change" }),
        ),
    ];
    let mut parent = "m0".to_owned();
    for i in 0..TURNS {
        let at = 10 * i + 1;
        let (u, a, r, w) = (
            format!("u{i}"),
            format!("a{i}"),
            format!("r{i}"),
            format!("w{i}"),
        );
        lines.push(message(
            &u,
            Some(&parent),
            at,
            json!({ "content": format!("question {i}"), "role": "user" }),
        ));
        lines.push(message(
            &a,
            Some(&u),
            at + 1,
            json!({ "content": [
                { "thinking": "t".repeat(1500), "type": "thinking" },
                { "text": format!("answer {i}"), "type": "text" },
                { "arguments": { "command": format!("echo {i}") }, "id": format!("c{i}"), "name": "bash", "type": "toolCall" },
            ], "role": "assistant" }),
        ));
        lines.push(message(
            &r,
            Some(&a),
            at + 2,
            json!({ "content": [{ "text": "x".repeat(24_000), "type": "text" }], "role": "toolResult", "toolCallId": format!("c{i}") }),
        ));
        lines.push(entry(
            at + 3,
            json!({ "content": "wake", "customType": "async-result", "id": w, "parentId": r, "type": "custom_message" }),
        ));
        parent = w;
    }
    lines.push(message(
        "b",
        Some(&format!("w{}", FORK - 1)),
        10 * TURNS,
        json!({ "content": "the other way", "role": "user" }),
    ));
    lines.push(entry(
        10 * TURNS + 1,
        json!({ "id": "l", "label": "checkpoint", "parentId": parent, "targetId": "u50", "type": "label" }),
    ));
    let unwritten = vec![
        message(
            "ut",
            Some("l"),
            10 * TURNS + 2,
            json!({ "content": "not written yet", "role": "user" }),
        ),
        message(
            "at",
            Some("ut"),
            10 * TURNS + 3,
            json!({ "content": [{ "text": "held in memory", "type": "text" }], "role": "assistant" }),
        ),
        entry(
            10 * TURNS + 4,
            json!({ "id": "mu", "parentId": "at", "type": "model_usage" }),
        ),
    ];
    let written = lines
        .iter()
        .map(|l| format!("{l}\n"))
        .collect::<Vec<_>>()
        .concat();
    (written, unwritten)
}

/// The world with `WORKER` on a session file past 10 MB, the agent holding the unwritten tail with its leaf on `mu`.
fn rewind_world(dir: &Path) -> (Fixture, Router, As) {
    let (f, api, user) = world(Some(dir));
    let file = dir.join("session.jsonl");
    let (written, unwritten) = session();
    std::fs::write(&file, written).unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > 10 * 1024 * 1024);
    let mut s = f.rpc.0.lock().unwrap();
    s.children
        .get_mut(WORKER)
        .unwrap()
        .as_mut()
        .unwrap()
        .session = Some(file.to_string_lossy().into_owned());
    s.commands.insert(
        "get_entries".to_owned(),
        json!({ "entries": unwritten, "leafId": "mu" }),
    );
    s.commands
        .insert("navigate_tree".to_owned(), json!({ "cancelled": false }));
    drop(s);
    (f, api, user)
}

#[tokio::test]
async fn reads_a_session_past_agents_frame_cap_drawn_messages_only_with_the_unwritten_tail_and_live_leaf()
 {
    let dir = tempfile::tempdir().unwrap();
    let (f, api, _) = rewind_world(dir.path());
    let res = get(&api, &format!("/api/sessions/{WORKER}/tree")).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.text.len() < 1024 * 1024, "{} bytes", res.text.len());
    // Only what the agent holds past the file's last entry was asked of it.
    assert_eq!(
        commands_sent(&f.rpc),
        [json!({ "type": "get_entries", "since": "l" })]
    );
    let body = res.json();
    let nodes = body["nodes"].as_array().unwrap();
    // Every user message and assistant reply, the fork's and the unwritten ones; no result, wake, label or usage.
    assert_eq!(nodes.len(), 2 * TURNS + 3);
    assert!(
        nodes
            .iter()
            .all(|n| n["message"]["role"] == "user" || n["message"]["role"] == "assistant")
    );
    // The live leaf is the agent's (a usage entry), drawn as the message it hangs from.
    assert_eq!(body["leafId"], "at");
    let by_id = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap();
    // Each node hangs from its nearest drawn ancestor; the fork's two user messages from the same reply, oldest first.
    assert_eq!(by_id("u1")["parentId"], "a0");
    let forked: Vec<&Value> = nodes
        .iter()
        .filter(|n| n["parentId"] == format!("a{}", FORK - 1).as_str())
        .map(|n| &n["id"])
        .collect();
    assert_eq!(forked, [&json!(format!("u{FORK}")), &json!("b")]);
    assert_eq!(by_id("ut")["parentId"], format!("a{}", TURNS - 1).as_str());
    assert_eq!(by_id("u50")["label"], "checkpoint");
    // Depth first: the fork's first branch, to its end, before its second.
    let order: Vec<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
    let pos = |id: &str| order.iter().position(|o| *o == id).unwrap();
    assert!(pos(&format!("u{}", TURNS - 1)) < pos("b"));
    // A reply keeps its words and tool call, not its thinking.
    assert_eq!(
        by_id("a7")["message"]["content"],
        json!([
            { "text": "answer 7", "type": "text" },
            { "arguments": { "command": "echo 7" }, "id": "c7", "name": "bash", "type": "toolCall" },
        ])
    );
}

#[tokio::test]
async fn navigates_to_a_message_the_tree_drew_through_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (f, api, user) = rewind_world(dir.path());
    let res = post_as(
        &api,
        &format!("/api/sessions/{WORKER}/tree/navigate"),
        &json!({ "entryId": "u200" }),
        &user,
    )
    .await;
    assert_eq!(res.json(), json!({ "cancelled": false }));
    assert_eq!(
        commands_sent(&f.rpc),
        [json!({ "type": "navigate_tree", "entryId": "u200" })]
    );
}

/// What the agent's `compact` answers (`CompactionResult`).
fn compaction() -> Value {
    json!({
        "summary": "s",
        "shortSummary": "s",
        "firstKeptEntryId": "a1b2c3d4",
        "tokensBefore": 1200,
        "details": { "readFiles": [], "modifiedFiles": [] },
    })
}

#[tokio::test]
async fn the_system_prompt_labels_the_session_s_prompt_file_and_mcp_instructions_found_in_get_state()
 {
    let (f, api, _) = world(None);
    let path = crate::swarm::brief::session_prompt_path(
        &crate::swarm::panes::brief_dir(KEY, &f.world.state_dir()),
        WORKER,
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "<rule id=\"a\">Do it.</rule>\n").unwrap();
    let instructions = crate::profile::Role::Builder.instructions();
    let block = format!(
        "ctx\n### overlord\n{instructions}\n\n## User Instructions\n\n<rule id=\"a\">Do it.</rule>"
    );
    let units = |s: &str| s.encode_utf16().count();
    script(
        &f.rpc,
        &[(
            "get_state",
            json!({
                "systemPrompt": ["base", block],
                "dumpTools": [{ "name": "read", "description": "Read.", "parameters": { "type": "object" } }],
            }),
        )],
    );
    let res = get(&api, &format!("/api/sessions/{WORKER}/system-prompt")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let path = path.to_string_lossy();
    let mcp_end = units("ctx\n### overlord\n") + units(instructions);
    assert_eq!(
        res.json(),
        json!({
            "labelledBy": "overlord",
            "blocks": [
                { "text": "base", "spans": [{ "kind": "unlabelled", "label": "omp", "start": 0, "end": 4 }] },
                { "text": block, "spans": [
                    { "kind": "unlabelled", "label": "omp", "start": 0, "end": units(&block) },
                    { "kind": "overlord-mcp-instructions", "label": "overlord", "start": 4, "end": mcp_end },
                    { "kind": "overlord-brief", "label": "overlord session prompt", "path": path,
                      "start": units(&block) - units("<rule id=\"a\">Do it.</rule>"), "end": units(&block) },
                ]},
            ],
            "tools": [{ "name": "read", "description": "Read.", "parameters": { "type": "object" }, "origin": "unknown" }],
            "problems": [],
        })
    );
    assert_eq!(commands_sent(&f.rpc), [json!({ "type": "get_state" })]);

    script(&f.rpc, &[("get_state", json!({ "model": null }))]);
    let refused = get(&api, &format!("/api/sessions/{WORKER}/system-prompt")).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        refused
            .error()
            .starts_with("rpc Cid: get_state answered no system prompt to label: "),
        "{}",
        refused.error()
    );
    assert_eq!(
        get(&api, "/api/sessions/Nobody/system-prompt").await.status,
        StatusCode::NOT_FOUND
    );
}
