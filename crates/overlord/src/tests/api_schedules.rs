//! `/api/schedules`: the user's schedules through the router, as the panel's signed-in session and as a bearer.

use crate::tests::api_support;

use std::sync::Arc;
use std::time::Duration;

use crate::cron::index::{CronRowInput, add as cron_add};
use crate::cron::row::{find_row, format_row};
use crate::model::OneShot;
use crate::rpc::BoxFuture;
use api_support::{As, Fixture, KEY, Session, T0, app, get, post, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::Env;
use serde_json::{Value, json};

const P: &str = "project=%2Ftest%2Fworkspace";

/// A model that reads every text as weekdays at nine.
#[derive(Debug)]
struct Weekdays;

impl OneShot for Weekdays {
    fn complete<'a>(
        &'a self,
        _model: &'a str,
        _prompt: &'a str,
        _timeout: Duration,
        _env: &'a Env,
    ) -> BoxFuture<'a, String> {
        Box::pin(async { Ok("{\"cron\": \"0 9 * * 1-5\"}".to_owned()) })
    }
}

struct T {
    f: Fixture,
    app: Router,
    session: Session,
}

impl T {
    fn new() -> T {
        let mut f = Fixture::new();
        let catalog = f.world.root().join("models.json");
        std::fs::write(
            &catalog,
            r#"{"models":[{"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]}],
                "efforts":{"openai-codex/gpt-6.2-sol":["persistent"]}}"#,
        )
        .unwrap();
        f.env = f
            .env
            .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
        cron_add(
            &f.open_db(),
            KEY,
            &CronRowInput {
                name: "backup",
                schedule: "0 3 * * *",
                action: "backup.run",
                args: &json!({}),
            },
            T0,
        )
        .unwrap();
        let mut deps = f.deps();
        deps.web = Some(Fixture::web());
        let model: Arc<dyn OneShot> = Arc::new(Weekdays);
        deps.seams.schedules.model = Some(model);
        let session = sign_in(&f.open_db(), T0);
        T {
            app: app(deps),
            session,
            f,
        }
    }

    async fn as_user(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> api_support::Answer {
        send(
            &self.app,
            method,
            &format!("/api{path}"),
            &As::Session(self.session.clone()),
            body.map(Value::to_string).as_deref(),
        )
        .await
    }
}

fn input() -> Value {
    json!({
        "title": "Summarise yesterday's merged PRs",
        "schedule": "0 9 * * 1-5",
        "profile": "documentalist",
        "model": null,
        "prompt": "Read yesterday's merged pull requests and write a one-page summary.",
        "enabled": true
    })
}

#[tokio::test]
async fn the_user_adds_an_enabled_schedule_and_lists_it_with_the_roles() {
    let t = T::new();
    let added = t
        .as_user(Method::POST, &format!("/schedules?{P}"), Some(&input()))
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let added = added.json();
    assert_eq!(
        (
            &added["name"],
            &added["enabled"],
            &added["proposed_by"],
            &added["profile"]
        ),
        (
            &json!("summarise-yesterday-s-merged-prs"),
            &json!(true),
            &Value::Null,
            &json!("documentalist")
        )
    );
    let listed = get(&t.app, &format!("/api/schedules?{P}")).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
    let listed = listed.json();
    let names: Vec<&str> = listed["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["summarise-yesterday-s-merged-prs"],
        "the system row is not listed"
    );
    let roles: Vec<&str> = listed["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["worker", "documentalist"]);
}

#[tokio::test]
async fn saving_a_schedule_checks_a_changed_model_but_does_not_require_its_old_provider() {
    let t = T::new();
    let mut body = input();
    body["name"] = json!("digest");
    for invalid in [
        "missing/gpt-6.2-sol:persistent",
        "openai-codex/gpt-6.2-sol:high",
    ] {
        body["model"] = json!(invalid);
        let refused = t
            .as_user(Method::POST, &format!("/schedules?{P}"), Some(&body))
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }
    assert!(find_row(&t.f.open_db(), KEY, "digest").unwrap().is_none());

    let selected = "openai-codex/gpt-6.2-sol:persistent";
    body["model"] = json!(selected);
    let added = t
        .as_user(Method::POST, &format!("/schedules?{P}"), Some(&body))
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    assert_eq!(added.json()["model"], selected);

    let path = format!("/schedules/digest?{P}");
    body["model"] = json!("openai-codex/gpt-6.2-sol:high");
    let refused = t.as_user(Method::PUT, &path, Some(&body)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);

    std::fs::write(t.f.world.root().join("models.json"), r#"{"models":[]}"#).unwrap();
    body["title"] = json!("A changed title");
    body["model"] = json!(selected);
    let edited = t.as_user(Method::PUT, &path, Some(&body)).await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text);
    assert_eq!(edited.json()["title"], "A changed title");
    assert_eq!(edited.json()["model"], selected);
}

#[tokio::test]
async fn a_schedule_can_change_to_a_literal_model_with_the_same_legacy_label() {
    let t = T::new();
    std::fs::write(
        t.f.world.root().join("models.json"),
        r#"{"models":[
            {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]},
            {"provider":"openai-codex","id":"gpt-6.2-sol:persistent"}
        ],"efforts":{
            "openai-codex/gpt-6.2-sol":["persistent"],
            "openai-codex/gpt-6.2-sol:persistent":[]
        }}"#,
    )
    .unwrap();

    let model = "openai-codex/gpt-6.2-sol";
    let literal = "openai-codex/gpt-6.2-sol:persistent";
    let mut body = input();
    body["name"] = json!("digest");
    body["model"] = json!(model);
    let pair = json!({ "model": model, "thinking": "persistent" });
    body["modelChoice"] = pair.clone();
    let add = format!("/schedules?{P}");
    let refused = t.as_user(Method::POST, &add, Some(&body)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(find_row(&t.f.open_db(), KEY, "digest").unwrap().is_none());

    body["model"] = json!(literal);
    let added = t.as_user(Method::POST, &add, Some(&body)).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let added = added.json();
    assert_eq!(added["model"], literal);
    assert_eq!(added["modelChoice"], pair);

    let literal_choice = json!({ "model": literal, "thinking": null });
    body["modelChoice"] = literal_choice.clone();
    let edit = format!("/schedules/digest?{P}");
    let edited = t.as_user(Method::PUT, &edit, Some(&body)).await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text);
    let edited = edited.json();
    assert_eq!(edited["model"], literal);
    assert_eq!(edited["modelChoice"], literal_choice);

    std::fs::write(
        t.f.world.root().join("models.json"),
        r#"{"models":[{"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]}],
            "efforts":{"openai-codex/gpt-6.2-sol":["persistent"]}}"#,
    )
    .unwrap();
    body["title"] = json!("A changed title");
    let edited = t.as_user(Method::PUT, &edit, Some(&body)).await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text);
    assert_eq!(edited.json()["title"], "A changed title");
    assert_eq!(edited.json()["modelChoice"], literal_choice);
}

#[tokio::test]
async fn a_bearer_is_refused_a_change_and_a_system_row_is_refused_to_the_user() {
    let t = T::new();
    let refused = post(&t.app, &format!("/api/schedules?{P}"), &input()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    let before = format_row(&find_row(&t.f.open_db(), KEY, "backup").unwrap().unwrap()).unwrap();
    for (method, path, body) in [
        (Method::POST, "/schedules/backup/pause", None),
        (Method::POST, "/schedules/backup/resume", None),
        (Method::POST, "/schedules/backup/run", None),
        (Method::DELETE, "/schedules/backup", None),
        (Method::PUT, "/schedules/backup", Some(input())),
    ] {
        let res = t
            .as_user(method.clone(), &format!("{path}?{P}"), body.as_ref())
            .await;
        assert_eq!(
            res.status,
            StatusCode::CONFLICT,
            "{method} {path}: {}",
            res.text
        );
        assert_eq!(
            res.error(),
            "backup is a system schedule: change it in Settings → Schedules"
        );
    }
    let after = format_row(&find_row(&t.f.open_db(), KEY, "backup").unwrap().unwrap()).unwrap();
    assert_eq!(before, after);
    let missing = t
        .as_user(Method::POST, &format!("/schedules/nope/pause?{P}"), None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    let no_workspace = get(&t.app, "/api/schedules?project=%2Fnope").await;
    assert_eq!(
        no_workspace.status,
        StatusCode::NOT_FOUND,
        "{}",
        no_workspace.text
    );
}

#[tokio::test]
async fn the_user_pauses_edits_and_removes_a_schedule() {
    let t = T::new();
    let mut body = input();
    body["name"] = json!("digest");
    let added = t
        .as_user(Method::POST, &format!("/schedules?{P}"), Some(&body))
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let paused = t
        .as_user(Method::POST, &format!("/schedules/digest/pause?{P}"), None)
        .await;
    assert_eq!(paused.json()["enabled"], json!(false), "{}", paused.text);
    body["schedule"] = json!("30 8 * * 1");
    body["name"] = json!("ignored");
    let edited = t
        .as_user(Method::PUT, &format!("/schedules/digest?{P}"), Some(&body))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text);
    let edited = edited.json();
    assert_eq!(
        (&edited["name"], &edited["schedule"], &edited["enabled"]),
        (&json!("digest"), &json!("30 8 * * 1"), &json!(true))
    );
    let removed = t
        .as_user(Method::DELETE, &format!("/schedules/digest?{P}"), None)
        .await;
    assert_eq!(
        removed.json(),
        json!({ "removed": "digest" }),
        "{}",
        removed.text
    );
}

#[tokio::test]
async fn explain_reads_words_through_the_model_and_cron_as_is() {
    let t = T::new();
    let words = t
        .as_user(
            Method::POST,
            &format!("/schedules/explain?{P}"),
            Some(&json!({ "text": "every weekday at 9am" })),
        )
        .await;
    assert_eq!(words.status, StatusCode::OK, "{}", words.text);
    let words = words.json();
    assert_eq!(
        (&words["schedule"], &words["source"], &words["words"]),
        (
            &json!("0 9 * * 1-5"),
            &json!("model"),
            &json!("every weekday at 09:00")
        )
    );
    assert_eq!(words["next"].as_array().unwrap().len(), 5);
    let cron = post(
        &t.app,
        &format!("/api/schedules/explain?{P}"),
        &json!({ "text": "*/15 * * * *" }),
    )
    .await;
    assert_eq!(cron.status, StatusCode::OK, "{}", cron.text);
    assert_eq!(
        (&cron.json()["source"], &cron.json()["words"]),
        (&json!("cron"), &json!("every 15 minutes"))
    );
}
