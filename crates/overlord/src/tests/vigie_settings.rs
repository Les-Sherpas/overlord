//! The settings page while Vigie is on (design spec §4.7, §12 D11): Vigie's rows (`GET /v1/settings`) join Overlord's in
//! the sections `vigie::merge` gives them, their editors name the workspace, a write to one of them forwards to
//! `/v1/settings/{id}` once the main-only gate passed, Vigie down leaves Overlord's own rows alone, and while Vigie is
//! off the page is Overlord's alone, nothing is sent and a write to a row of Vigie's is refused.

use crate::tests::api_support;
use crate::tests::vigie_contract::assert_sent_fits;
use crate::vigie::client::VIGIE_USER_CALLER;

use crate::config::daemon::DaemonFile;
use crate::vigie::config;
use api_support::{As, Fixture, KEY, T0, app, audit_rows, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::http::HttpRoute;
use overlord_testkit::fake_origin;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const VIGIE_TOKEN: &str = "vigie-service-token-3";

struct World {
    f: Fixture,
    app: Router,
    fake: FakeVigie,
    session: As,
    /// The page as Overlord draws it alone (Vigie off).
    local: Value,
}

fn p() -> String {
    format!("project={}", KEY.replace('/', "%2F"))
}

async fn world() -> World {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("vigie-picker-catalog.json");
    std::fs::write(
        &catalog,
        json!({
            "models": [
                {"provider": "openai-codex", "id": "gpt-6.1-terra"},
                {"provider": "openai-codex", "id": "gpt-6.1-terra:batch"},
                {"provider": "mimic", "id": "titles"},
                {"provider": "mimic", "id": "from-vigie"}
            ],
            "efforts": {
                "openai-codex/gpt-6.1-terra": ["high"],
                "openai-codex/gpt-6.1-terra:batch": [],
                "mimic/titles": [],
                "mimic/from-vigie": ["high"]
            }
        })
        .to_string(),
    )
    .unwrap();
    f.env = f
        .env
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
    let mut deps = f.deps();
    deps.web = Some(Fixture::web());
    let session = sign_in(&f.open_db(), T0);
    let app = app(deps);
    let fake = FakeVigie::start(&f.env);
    let file = DaemonFile::of(&f.env);
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    config::write_token(&f.env, VIGIE_TOKEN).unwrap();
    fake.require_token(VIGIE_TOKEN);
    let local = send(
        &app,
        Method::GET,
        &format!("/api/settings?{}", p()),
        &As::Bearer,
        None,
    )
    .await
    .json();
    file.write(config::ENABLED_SETTING, "on").unwrap();
    World {
        f,
        app,
        fake,
        session: As::Session(session),
        local,
    }
}

fn rows(page: &Value) -> &Vec<Value> {
    page["rows"].as_array().unwrap()
}

fn ids(page: &Value) -> Vec<String> {
    rows(page)
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect()
}

fn row<'v>(page: &'v Value, id: &str) -> &'v Value {
    rows(page)
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

/// A row of Vigie's: `id` showing `value`, its editors as Vigie writes them (no workspace).
fn vigie_row(id: &str, value: &str) -> Value {
    let control = if id.starts_with("prompt.") {
        json!({"k": "prompt"})
    } else if id == "scout.slack" {
        json!({"k": "allowlist", "source": "slack"})
    } else {
        json!({"k": "text"})
    };
    json!({
        "id": id, "label": id, "value": value, "section": "Scouts", "tab": "integrations",
        "source": "vigie", "applies": "live", "note": "A setting of Vigie's.", "control": control,
        "changed": false, "visible": true,
        "set": ["config", "set", "--id", id, "--value", "VALUE"],
        "unset": ["config", "unset", "--id", id],
    })
}

fn vigie_rows() -> Vec<Value> {
    vec![
        vigie_row("scout.model", "mimic/from-vigie"),
        vigie_row("models.default", "mimic/default"),
        vigie_row("replies.model", "mimic/replies"),
        vigie_row("scout.fetch-limit", "42"),
        vigie_row("delivery.ntfy-url", "https://ntfy.example"),
        vigie_row("prompt.reply-draft", "A voice from Vigie"),
    ]
}

impl World {
    async fn page(&self) -> api_support::Answer {
        send(
            &self.app,
            Method::GET,
            &format!("/api/settings?{}", p()),
            &As::Bearer,
            None,
        )
        .await
    }

    async fn write(
        &self,
        method: Method,
        id: &str,
        who: &As,
        body: Option<&Value>,
    ) -> api_support::Answer {
        let body = body.map(Value::to_string);
        send(
            &self.app,
            method,
            &format!("/api/settings/{id}?{}", p()),
            who,
            body.as_deref(),
        )
        .await
    }
}

#[tokio::test]
async fn vigie_s_rows_join_overlord_s_in_the_sections_the_merge_gives_them() {
    let w = world().await;
    w.fake.route(
        "GET",
        "/v1/settings",
        Answer::json(200, &json!(vigie_rows())),
    );
    let page = w.page().await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    let page = page.json();

    let sent = w.fake.requests_to("GET", "/v1/settings");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].header("authorization"),
        Some(format!("Bearer {VIGIE_TOKEN}").as_str())
    );
    assert_eq!(sent[0].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    assert_sent_fits("get", &sent[0].path, &sent[0].raw);

    // Overlord's own rows come first, as the page draws them without Vigie, but for the switch and the address's health.
    let own = rows(&w.local).len();
    for (merged, local) in rows(&page).iter().zip(rows(&w.local)) {
        assert_eq!(merged["id"], local["id"]);
        match local["id"].as_str().unwrap() {
            "vigie.enabled" => assert_eq!(merged["value"], "on"),
            "vigie.url" => {}
            id => assert_eq!(merged, local, "Overlord's own row {id} is as it was"),
        }
    }
    assert_eq!(page["sections"], w.local["sections"]);
    // Vigie's rows follow, in Vigie's order, each in the section and under the heading the merge gives it, its value
    // Vigie's.
    let theirs = &rows(&page)[own..];
    let drawn: Vec<(&str, &str, Option<&str>, &str)> = theirs
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap(),
                r["section"].as_str().unwrap(),
                r["part"].as_str(),
                r["value"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        drawn,
        [
            ("scout.model", "Models", None, "mimic/from-vigie"),
            ("models.default", "Models", None, "mimic/default"),
            ("replies.model", "Models", None, "mimic/replies"),
            ("scout.fetch-limit", "Integrations", Some("Scouts"), "42"),
            (
                "delivery.ntfy-url",
                "Integrations",
                None,
                "https://ntfy.example"
            ),
            (
                "prompt.reply-draft",
                "Roles",
                Some("Task prompts"),
                "A voice from Vigie"
            ),
        ]
    );
}

#[tokio::test]
async fn vigie_s_editors_name_the_workspace_as_overlord_s_do() {
    let w = world().await;
    w.fake.route(
        "GET",
        "/v1/settings",
        Answer::json(200, &json!(vigie_rows())),
    );
    let page = w.page().await.json();
    assert_eq!(
        row(&page, "scout.fetch-limit")["set"],
        json!([
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "scout.fetch-limit",
            "--value",
            "VALUE"
        ])
    );
}

/// A row exactly as Vigie 0.2.1's `GET /v1/settings` writes it: its section `Scout`, its tab `automation`.
fn vigie_0_2_1_scout_row() -> Value {
    json!({
        "applies": "live", "control": {"k": "number", "min": 1}, "default": "50", "id": "scout.fetch-limit",
        "label": "Messages per fetch", "note": "How many messages a scout reads per fetch.", "section": "Scout",
        "set": ["config", "set", "--id", "scout.fetch-limit", "--value", "{value}"],
        "source": "settings table (unset: default 50)", "unset": ["config", "unset", "--id", "scout.fetch-limit"],
        "value": "50", "tab": "automation", "changed": false, "visible": true,
    })
}

#[tokio::test]
async fn vigie_0_2_1_s_scout_section_is_drawn_as_overlord_s_scouts() {
    let w = world().await;
    w.fake.route(
        "GET",
        "/v1/settings",
        Answer::json(200, &json!([vigie_0_2_1_scout_row()])),
    );
    let page = w.page().await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    let page = page.json();
    let fetch_limit = row(&page, "scout.fetch-limit");
    assert_eq!(fetch_limit["section"], "Integrations");
    assert_eq!(fetch_limit["part"], "Scouts");
    assert!(fetch_limit.get("tab").is_none());
    assert_eq!(fetch_limit["value"], "50");
}

#[test]
fn vigie_s_scout_section_reads_as_integrations_and_its_cloud_tab_is_dropped() {
    use crate::config::row::{Section, SettingRow};
    let row: SettingRow = serde_json::from_value(vigie_0_2_1_scout_row()).unwrap();
    assert_eq!(row.row.section, Section::Integrations);
    let written = serde_json::to_value(&row).unwrap();
    assert_eq!(written["section"], "Integrations");
    assert!(written.get("tab").is_none(), "{written}");
}

#[tokio::test]
async fn a_vigie_row_in_a_section_overlord_does_not_know_is_still_refused() {
    let w = world().await;
    let mut unknown = vigie_0_2_1_scout_row();
    unknown["section"] = json!("Radar");
    w.fake
        .route("GET", "/v1/settings", Answer::json(200, &json!([unknown])));
    let misfit = w.page().await;
    assert_eq!(misfit.status, StatusCode::CONFLICT, "{}", misfit.text);
    assert!(
        misfit.text.contains(
            "Vigie answered what does not fit: unknown variant `Radar`, expected one of `Models`, `Roles`, \
             `Sessions`, `Supervision`, `Merge`, `Security`, `Nodes`, `Memory`, `Automation`, `Integrations`, \
             `Panel`, `Vocabulary`, `Host`"
        ),
        "{}",
        misfit.text
    );
}

#[tokio::test]
async fn vigie_down_leaves_overlord_s_rows_alone_and_the_page_whole() {
    let w = world().await;
    let expected: Vec<String> = ids(&w.local);
    assert!(expected.iter().any(|i| i == "mimic.url"));

    // Nothing listens: the page is Overlord's rows, 200.
    let closed = {
        let closed = fake_origin();
        w.f.env.http_routes().serve(&closed, HttpRoute::Refused);
        closed
    };
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, &closed)
        .unwrap();
    let page = w.page().await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    assert_eq!(ids(&page.json()), expected);
    assert_eq!(page.json()["tabs"], w.local["tabs"]);

    // No address, a wrong token, a Vigie that errs or answers what is no list: the same page.
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, &w.fake.url())
        .unwrap();
    for answer in [
        Answer::json(401, &json!({"error": "bad token"})),
        Answer::json(500, &json!({"error": "boom"})),
        Answer::text(200, "not json"),
        Answer::json(200, &json!({"rows": []})),
    ] {
        w.fake.route("GET", "/v1/settings", answer);
        assert_eq!(ids(&w.page().await.json()), expected);
    }
    // A list whose rows are not rows is an error, not a page without them.
    w.fake.route(
        "GET",
        "/v1/settings",
        Answer::json(200, &json!([{"id": "scout.model"}])),
    );
    let misfit = w.page().await;
    assert_eq!(misfit.status, StatusCode::CONFLICT, "{}", misfit.text);
    assert!(
        misfit.text.contains("Vigie answered what does not fit"),
        "{}",
        misfit.text
    );
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, "")
        .unwrap();
    assert_eq!(ids(&w.page().await.json()), expected);
}

#[tokio::test]
async fn while_vigie_is_off_the_page_is_overlord_s_alone_and_a_write_to_vigie_s_row_is_refused() {
    let w = world().await;
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    w.fake.route(
        "GET",
        "/v1/settings",
        Answer::json(200, &json!(vigie_rows())),
    );
    let page = w.page().await.json();
    assert_eq!(ids(&page), ids(&w.local));
    for (shown, local) in rows(&page).iter().zip(rows(&w.local)) {
        if local["id"] == "vigie.enabled" {
            assert_eq!(shown["value"], "off");
        } else {
            assert_eq!(shown, local, "row {}", local["id"]);
        }
    }
    for id in ["scout.model", "prompt.reply-draft"] {
        let put = w
            .write(
                Method::PUT,
                id,
                &w.session,
                Some(&json!({"value": "mimic/x"})),
            )
            .await;
        assert_eq!(put.status, StatusCode::CONFLICT, "{id}: {}", put.text);
        assert_eq!(
            put.error(),
            format!("no setting '{id}': overlord config get lists them")
        );
    }
    let unset = w
        .write(Method::DELETE, "scout.fetch-limit", &w.session, None)
        .await;
    assert_eq!(unset.status, StatusCode::CONFLICT, "{}", unset.text);
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());
}

#[tokio::test]
async fn a_write_to_one_of_vigie_s_rows_goes_to_vigie_as_the_user_and_its_answer_is_the_route_s() {
    let w = world().await;
    let model = "openai-codex/gpt-6.1-terra";
    let literal = format!("{model}:batch");
    let old_catalog = send(
        &w.app,
        Method::GET,
        "/api/models?kind=vigie",
        &w.session,
        None,
    )
    .await;
    assert_eq!(old_catalog.status, StatusCode::OK, "{}", old_catalog.text);
    assert!(
        old_catalog.json()["models"]
            .as_array()
            .unwrap()
            .contains(&json!(literal))
    );
    assert!(
        old_catalog.json()["no_messages"]
            .as_array()
            .unwrap()
            .contains(&json!(literal))
    );
    let old = w
        .write(
            Method::PUT,
            "scout.model",
            &w.session,
            Some(&json!({"value": model})),
        )
        .await;
    assert_eq!(old.status, StatusCode::CONFLICT, "{}", old.text);
    assert_eq!(w.fake.requests_to("PUT", "/v1/settings/scout.model"), []);
    w.fake.route(
        "GET",
        "/v1/health",
        Answer::json(200, &json!({"omp_model_selectors": true})),
    );
    let requested_effort = send(
        &w.app,
        Method::PUT,
        &format!("/api/settings/scout.model/model?{}", p()),
        &w.session,
        Some(&json!({"model": model, "thinking": "high"}).to_string()),
    )
    .await;
    assert_eq!(
        requested_effort.status,
        StatusCode::CONFLICT,
        "{}",
        requested_effort.text
    );
    assert_eq!(w.fake.requests_to("PUT", "/v1/settings/scout.model"), []);
    let catalog = send(
        &w.app,
        Method::GET,
        "/api/models?kind=vigie",
        &w.session,
        None,
    )
    .await;
    assert_eq!(catalog.status, StatusCode::OK, "{}", catalog.text);
    assert!(catalog.json()["thinking"].get(model).is_none());
    assert!(
        catalog.json()["models"]
            .as_array()
            .unwrap()
            .contains(&json!(model))
    );
    assert!(
        !catalog.json()["no_messages"]
            .as_array()
            .unwrap()
            .contains(&json!(model))
    );
    assert!(
        catalog.json()["no_messages"]
            .as_array()
            .unwrap()
            .contains(&json!(literal))
    );

    let mut written = vigie_row("scout.model", model);
    written["set"] = json!(["config", "set", "--id", "scout.model", "--value", "VALUE"]);
    w.fake.push(
        "PUT",
        "/v1/settings/scout.model",
        Answer::json(200, &written),
    );
    let put = w
        .write(
            Method::PUT,
            "scout.model",
            &w.session,
            Some(&json!({"value": model})),
        )
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text);
    // The row as the page draws it: its editor names the workspace.
    let row = put.json();
    assert_eq!(row["value"], model);
    assert_eq!(row["control"]["k"], "model");
    assert_eq!(
        row["set"],
        json!([
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "scout.model",
            "--value",
            "VALUE"
        ])
    );
    let sent = w.fake.requests_to("PUT", "/v1/settings/scout.model");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].json(), json!({"value": model}));
    assert_eq!(sent[0].header("content-type"), Some("application/json"));
    assert_eq!(sent[0].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    assert_eq!(
        sent[0].header("authorization"),
        Some(format!("Bearer {VIGIE_TOKEN}").as_str())
    );
    assert_eq!(sent[0].query_pairs(), []);
    assert_sent_fits("put", &sent[0].path, &sent[0].raw);

    // Audited as the local write is: the verb, the id, the value.
    let (_, verb, target, outcome, detail) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!((verb.as_str(), outcome.as_str()), ("setting.set", "ok"));
    assert_eq!(
        (target.as_deref(), detail.as_deref()),
        (Some("scout.model"), Some(model))
    );

    // A prompt records its length, not its words; an allowlist, that one was added or removed.
    w.fake.push(
        "PUT",
        "/v1/settings/prompt.reply-draft",
        Answer::json(200, &vigie_row("prompt.reply-draft", "Hello")),
    );
    let prompt = w
        .write(
            Method::PUT,
            "prompt.reply-draft",
            &w.session,
            Some(&json!({"value": "Hello"})),
        )
        .await;
    assert_eq!(prompt.status, StatusCode::OK, "{}", prompt.text);
    assert_eq!(
        audit_rows(&w.f.open_db())
            .into_iter()
            .next()
            .unwrap()
            .4
            .as_deref(),
        Some("5 bytes")
    );
    w.fake.push(
        "PUT",
        "/v1/settings/scout.slack",
        Answer::json(200, &vigie_row("scout.slack", "C1")),
    );
    let list = w
        .write(
            Method::PUT,
            "scout.slack",
            &w.session,
            Some(&json!({"value": "-C1"})),
        )
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.text);
    assert_eq!(
        audit_rows(&w.f.open_db())
            .into_iter()
            .next()
            .unwrap()
            .4
            .as_deref(),
        Some("removed one")
    );
}

#[tokio::test]
async fn vigie_s_refusals_and_silence_come_back_as_they_are() {
    let w = world().await;
    w.fake.push(
        "PUT",
        "/v1/settings/scout.model",
        Answer::json(
            409,
            &json!({"error": "scout rejected the advertised model"}),
        ),
    );
    let refused = w
        .write(
            Method::PUT,
            "scout.model",
            &w.session,
            Some(&json!({"value": "mimic/from-vigie:high"})),
        )
        .await;
    assert_eq!(
        (refused.status, refused.error()),
        (
            StatusCode::CONFLICT,
            "scout rejected the advertised model".to_owned()
        )
    );
    let (_, verb, _, outcome, _) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str()),
        ("setting.set", "refused")
    );
    w.fake.push(
        "DELETE",
        "/v1/settings/scout.fetch-limit",
        Answer::json(404, &json!({"error": "not a Vigie setting"})),
    );
    let gone = w
        .write(Method::DELETE, "scout.fetch-limit", &w.session, None)
        .await;
    assert_eq!(
        (gone.status, gone.error()),
        (StatusCode::NOT_FOUND, "not a Vigie setting".to_owned())
    );

    // Vigie silent: overlordd's own 503, saying where it asked.
    let closed = {
        let closed = fake_origin();
        w.f.env.http_routes().serve(&closed, HttpRoute::Refused);
        closed
    };
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, &closed)
        .unwrap();
    for (method, id, body) in [
        (
            Method::PUT,
            "scout.model",
            Some(json!({"value": "mimic/from-vigie:high"})),
        ),
        (Method::DELETE, "scout.model", None),
        (Method::POST, "scout.source.slack/remove", None),
    ] {
        let answer = w.write(method.clone(), id, &w.session, body.as_ref()).await;
        assert_eq!(
            answer.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {id}: {}",
            answer.text
        );
        assert!(
            answer
                .error()
                .starts_with(&format!("Vigie unreachable at {closed}: ")),
            "{}",
            answer.error()
        );
    }
}

#[tokio::test]
async fn unset_and_remove_forward_to_their_routes() {
    let w = world().await;
    w.fake.push(
        "DELETE",
        "/v1/settings/scout.fetch-limit",
        Answer::json(200, &vigie_row("scout.fetch-limit", "default")),
    );
    let unset = w
        .write(Method::DELETE, "scout.fetch-limit", &w.session, None)
        .await;
    assert_eq!(unset.status, StatusCode::OK, "{}", unset.text);
    assert_eq!(unset.json()["value"], "default");
    let sent = w
        .fake
        .requests_to("DELETE", "/v1/settings/scout.fetch-limit");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].raw.is_empty(), sent[0].header("vigie-caller")),
        (true, Some(VIGIE_USER_CALLER))
    );
    assert_sent_fits("delete", &sent[0].path, &sent[0].raw);

    w.fake.push(
        "POST",
        "/v1/settings/scout.source.slack/remove",
        Answer::json(200, &json!({"removed": "scout.source.slack"})),
    );
    let removed = w
        .write(Method::POST, "scout.source.slack/remove", &w.session, None)
        .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(removed.json(), json!({"removed": "scout.source.slack"}));
    let sent = w
        .fake
        .requests_to("POST", "/v1/settings/scout.source.slack/remove");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].raw.is_empty(), sent[0].header("vigie-caller")),
        (true, Some(VIGIE_USER_CALLER))
    );
    assert_sent_fits("post", &sent[0].path, &sent[0].raw);

    // Vigie's own word on a scout that is not listed.
    w.fake.push(
        "POST",
        "/v1/settings/scout.source.whatsapp/remove",
        Answer::json(
            409,
            &json!({"error": "no listed scout scout.source.whatsapp"}),
        ),
    );
    let refused = w
        .write(
            Method::POST,
            "scout.source.whatsapp/remove",
            &w.session,
            None,
        )
        .await;
    assert_eq!(
        (refused.status, refused.error()),
        (
            StatusCode::CONFLICT,
            "no listed scout scout.source.whatsapp".to_owned()
        )
    );
}

#[tokio::test]
async fn the_gates_of_a_write_run_before_it_goes_to_vigie() {
    let w = world().await;
    let value = json!({"value": "mimic/x"});
    // `scout.source.*` is removed by the web panel only; the bearer is told its own verb.
    let refused = w
        .write(Method::POST, "scout.source.slack/remove", &As::Bearer, None)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(
        refused
            .error()
            .starts_with("scout.source.slack is removed by its own verb: overlord scout remove"),
        "{}",
        refused.error()
    );
    // Only a listed scout is removed through this route.
    let refused = w
        .write(Method::POST, "scout.model/remove", &w.session, None)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    // An unknown workspace is 409 as it is for every settings write; no credential is 401, a session without its
    // CSRF token is 403.
    let nobody = w
        .write(Method::PUT, "scout.model", &As::Nobody, Some(&value))
        .await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    let elsewhere = send(
        &w.app,
        Method::PUT,
        "/api/settings/scout.model?project=%2Fnowhere",
        &w.session,
        Some(&value.to_string()),
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::CONFLICT, "{}", elsewhere.text);
    // Too large: refused before Vigie hears of it.
    let big = json!({"value": "x".repeat(70 * 1024)});
    let large = w
        .write(Method::PUT, "scout.model", &w.session, Some(&big))
        .await;
    assert_eq!(
        large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        large.text
    );
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());
}

#[tokio::test]
async fn a_setting_overlord_owns_is_written_by_overlord_and_vigie_hears_nothing() {
    let w = world().await;
    for (id, value) in [
        ("prompt.footprint-rank", "Work well."),
        ("mimic.url", "http://127.0.0.1:8317"),
        ("navigator.model", "mimic/titles"),
    ] {
        let put = w
            .write(Method::PUT, id, &w.session, Some(&json!({"value": value})))
            .await;
        assert_eq!(put.status, StatusCode::OK, "{id}: {}", put.text);
        assert_eq!(put.json()["value"], value, "{id}");
    }
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());
}

#[tokio::test]
async fn a_setting_only_vigie_lists_is_written_to_vigie_and_read_back_from_it() {
    // `scout.user-name` came with Vigie 0.3.0: Overlord has no row of that id, so it is Vigie's, written and read there.
    let w = world().await;
    let id = "scout.user-name";
    w.fake.push(
        "PUT",
        "/v1/settings/scout.user-name",
        Answer::json(200, &vigie_row(id, "Loup,Louloup")),
    );
    let put = w
        .write(
            Method::PUT,
            id,
            &w.session,
            Some(&json!({"value": "Loup,Louloup"})),
        )
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text);
    assert_eq!(put.json()["value"], "Loup,Louloup");
    let sent = w.fake.requests_to("PUT", "/v1/settings/scout.user-name");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].json(), json!({"value": "Loup,Louloup"}));
    assert_sent_fits("put", &sent[0].path, &sent[0].raw);

    // A reload reads it from Vigie, drawn in the Scouts section.
    let mut listed = vigie_rows();
    listed.push(vigie_row(id, "Loup,Louloup"));
    w.fake
        .route("GET", "/v1/settings", Answer::json(200, &json!(listed)));
    let page = w.page().await.json();
    let shown = row(&page, id);
    assert_eq!(
        (&shown["value"], &shown["section"], &shown["part"]),
        (
            &json!("Loup,Louloup"),
            &json!("Integrations"),
            &json!("Scouts")
        )
    );

    // Vigie's refusal comes back in its own words, and its reset goes to Vigie too.
    let refusal = "scout.user-name takes names on one line, comma-separated (\"Camille, Cam\"), not \"a\\nb\"";
    w.fake.push(
        "PUT",
        "/v1/settings/scout.user-name",
        Answer::json(409, &json!({"error": refusal})),
    );
    let refused = w
        .write(Method::PUT, id, &w.session, Some(&json!({"value": "a\nb"})))
        .await;
    assert_eq!(
        (refused.status, refused.error()),
        (StatusCode::CONFLICT, refusal.to_owned())
    );
    w.fake.push(
        "DELETE",
        "/v1/settings/scout.user-name",
        Answer::json(200, &vigie_row(id, "")),
    );
    let unset = w.write(Method::DELETE, id, &w.session, None).await;
    assert_eq!(unset.status, StatusCode::OK, "{}", unset.text);
    assert_eq!(
        w.fake
            .requests_to("DELETE", "/v1/settings/scout.user-name")
            .len(),
        1
    );
}

// ── the `vigie.url` row carries Vigie's health (design spec §7) ─────────────────────────────────────────────────────

fn health(now: f64, pending: i64, stuck: i64) -> Value {
    json!({
        "ok": true, "version": "0.1.0", "now": now, "db": "ok", "mimic": "ok",
        "scheduler": "running",
        "outbox": {"pending": pending, "stuck": stuck, "oldest_ts": null},
        "cutover_ts": null
    })
}

#[tokio::test]
async fn the_vigie_url_row_shows_vigie_s_health_and_warns_of_stuck_events_and_a_skewed_clock() {
    let w = world().await;
    w.fake
        .route("GET", "/v1/settings", Answer::json(200, &json!([])));
    w.fake.route(
        "GET",
        "/v1/scouts",
        Answer::json(
            200,
            &json!([
                {"source": "slack", "next_scan": null, "run": {"at": null, "detail": null, "phase": "never"},
                 "scan_start_ts": null, "scan_end_ts": "2027-01-15T07:00:09Z"},
                {"source": "gmail-work", "next_scan": null, "run": {"at": null, "detail": null, "phase": "never"},
                 "scan_start_ts": null, "scan_end_ts": null},
            ]),
        ),
    );
    let local_row = row(&w.local, "vigie.url").clone();

    // In step, nothing stuck: the health on the note, no warning.
    w.fake.route(
        "GET",
        "/v1/health",
        Answer::json(200, &health(T0 + 60.0, 3, 0)),
    );
    let page = w.page().await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    let page = page.json();
    let shown = row(&page, "vigie.url");
    let note = shown["note"].as_str().unwrap();
    assert!(
        note.starts_with(local_row["note"].as_str().unwrap()),
        "{note}"
    );
    for part in [
        "Vigie 0.1.0, scheduler running.",
        "Outbox: 3 pending, 0 stuck.",
        "Last scans: slack 2027-01-15T07:00:09Z, gmail-work never.",
    ] {
        assert!(note.contains(part), "{part}: {note}");
    }
    assert_eq!(shown.get("warning"), None, "nothing to warn of");
    assert_eq!(shown["value"], local_row["value"]);
    let sent = w.fake.requests_to("GET", "/v1/health");
    assert_eq!(sent.len(), 1);
    assert_sent_fits("get", &sent[0].path, &sent[0].raw);

    // Stuck events, and a clock more than 60 s from overlordd's (either way).
    for (theirs, stuck, warning) in [
        (T0 + 61.0, 0, "Vigie clock off by 61s"),
        (T0 - 120.0, 0, "Vigie clock off by 120s"),
        (T0, 1, "1 event stuck"),
        (T0 + 300.0, 4, "4 events stuck; Vigie clock off by 300s"),
    ] {
        w.fake.route(
            "GET",
            "/v1/health",
            Answer::json(200, &health(theirs, 5, stuck)),
        );
        let page = w.page().await.json();
        assert_eq!(row(&page, "vigie.url")["warning"], warning);
    }

    // Vigie not answering health: the row says so.
    w.fake.route(
        "GET",
        "/v1/health",
        Answer::json(503, &json!({"error": "db unopenable"})),
    );
    let page = w.page().await.json();
    let warning = row(&page, "vigie.url")["warning"].as_str().unwrap();
    assert!(warning.contains("503"), "{warning}");
}

#[tokio::test]
async fn while_vigie_is_off_the_vigie_url_row_is_untouched_and_health_is_not_asked() {
    let w = world().await;
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let page = w.page().await.json();
    assert_eq!(row(&page, "vigie.url"), row(&w.local, "vigie.url"));
    assert_eq!(w.fake.requests().len(), 0);
}
