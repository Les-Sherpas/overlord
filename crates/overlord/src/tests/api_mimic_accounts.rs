//! `/mimic/accounts/*`: the Usage panel's account changes reach Mimic's account routes, answer the usage status read
//! afresh, refuse with the status the panel shows, and are audited. They move Mimic credentials, so only the user's own
//! web session may make one: a bearer token (in every `overlord omp`'s environment) is refused.

use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::api_support::{As, Fixture, T0, app, audit_rows, send, sign_in};
use super::mimic_pool_support::{FakePool, PoolAccount, wired_pool};

struct Api {
    f: Fixture,
    app: Router,
    session: As,
}

/// The API over a fixture whose Mimic is a hub holding `accounts`; the world's home holds no control file.
fn api(accounts: &[(&str, &str)]) -> (Api, FakePool) {
    let f = Fixture::new();
    let pool = wired_pool(&f.env, "/control", accounts);
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let session = As::Session(sign_in(&f.open_db(), T0));
    (
        Api {
            app: app(deps),
            f,
            session,
        },
        pool,
    )
}

impl Api {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> super::api_support::Answer {
        let text = body.map(|b| b.to_string());
        send(
            &self.app,
            method,
            &format!("/api{path}"),
            &self.session,
            text.as_deref(),
        )
        .await
    }

    /// The newest audit row: `(verb, target, outcome)`.
    fn last_audit(&self) -> (String, Option<String>, String) {
        let (_, verb, target, outcome, _) =
            audit_rows(&self.f.open_db()).into_iter().next().unwrap();
        (verb, target, outcome)
    }
}

/// `status.accounts` of a usage status answer, as `(id, label, enabled)`.
fn pool_of(answer: &Value) -> Vec<(String, String, bool)> {
    answer["status"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["id"].as_str().unwrap().to_owned(),
                a["label"].as_str().unwrap().to_owned(),
                a["enabled"].as_bool().unwrap(),
            )
        })
        .collect()
}

/// One account of the fake pool, as `pool.accounts()` reports it.
fn account(id: &str, label: &str, enabled: bool) -> PoolAccount {
    PoolAccount {
        id: id.to_owned(),
        label: label.to_owned(),
        enabled,
    }
}

fn usage_keys(answer: &Value) -> Vec<&str> {
    answer["status"]["usage"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["key"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_sign_in_started_and_finished_adds_the_account_and_answers_the_fresh_usage() {
    let (api, pool) = api(&[("1", "Work")]);
    // The held answer the finish must not serve: read before the account exists.
    let before = api.call(Method::GET, "/usage/status?project=x", None).await;
    assert_eq!(pool_of(&before.json()).len(), 1);

    let started = api
        .call(Method::POST, "/mimic/accounts/sign-in", None)
        .await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text);
    let url = started.json()["url"].as_str().unwrap().to_owned();
    assert_eq!(url, "https://claude.example/oauth/authorize?state=state-1");
    assert_eq!(
        api.last_audit(),
        (
            "mimic-account.sign-in".to_owned(),
            Some("mimic".to_owned()),
            "ok".to_owned()
        )
    );

    let wrong = api
        .call(
            Method::POST,
            "/mimic/accounts/sign-in/finish",
            Some(json!({"code": "abc#state-7"})),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        wrong.error(),
        "Mimic: the pasted state does not match this sign-in"
    );

    let finished = api
        .call(
            Method::POST,
            "/mimic/accounts/sign-in/finish",
            Some(json!({"code": "  abc#state-1 ", "label": " Spare "})),
        )
        .await;
    assert_eq!(finished.status, StatusCode::OK, "{}", finished.text);
    let fresh = finished.json();
    assert_eq!(
        pool_of(&fresh),
        vec![
            ("1".to_owned(), "Work".to_owned(), true),
            ("n2".to_owned(), "Spare".to_owned(), true)
        ]
    );
    assert_eq!(usage_keys(&fresh), vec!["acct-1", "acct-n2"]);
    assert_eq!(
        pool.requests()
            .iter()
            .find(|r| r.path == "/control/oauth/finish" && r.body["code"] == "abc#state-1")
            .map(|r| r.body.clone()),
        Some(json!({"code": "abc#state-1", "label": "Spare"}))
    );
    assert_eq!(api.last_audit().0, "mimic-account.sign-in-finish");
}

#[tokio::test]
async fn an_account_switched_off_stays_listed_without_usage_and_a_removed_one_is_gone() {
    let (api, pool) = api(&[("1", "Work"), ("2", "Home")]);
    let off = api
        .call(
            Method::PATCH,
            "/mimic/accounts/2",
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    let off = off.json();
    assert_eq!(
        pool_of(&off),
        vec![
            ("1".to_owned(), "Work".to_owned(), true),
            ("2".to_owned(), "Home".to_owned(), false)
        ]
    );
    assert_eq!(usage_keys(&off), vec!["acct-1"]);
    assert_eq!(
        api.last_audit(),
        (
            "mimic-account.change".to_owned(),
            Some("2".to_owned()),
            "ok".to_owned()
        )
    );

    let removed = api.call(Method::DELETE, "/mimic/accounts/1", None).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(
        pool_of(&removed.json()),
        vec![("2".to_owned(), "Home".to_owned(), false)]
    );
    assert_eq!(pool.accounts().len(), 1);
    assert_eq!(api.last_audit().0, "mimic-account.remove");
}

#[tokio::test]
async fn an_account_renamed_or_the_accounts_reordered_answer_mimics_names_and_order() {
    let (api, pool) = api(&[("1", "Work"), ("2", "Home"), ("3", "Spare")]);
    let renamed = api
        .call(
            Method::PATCH,
            "/mimic/accounts/2",
            Some(json!({"label": "  Family "})),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.text);
    assert_eq!(
        pool_of(&renamed.json()),
        vec![
            ("1".to_owned(), "Work".to_owned(), true),
            ("2".to_owned(), "Family".to_owned(), true),
            ("3".to_owned(), "Spare".to_owned(), true)
        ]
    );
    // Trimmed, and only the name: the account's switch is left as it is.
    assert_eq!(
        pool.requests()
            .iter()
            .find(|r| r.method == "PATCH")
            .map(|r| r.body.clone()),
        Some(json!({"label": "Family"}))
    );
    assert_eq!(api.last_audit().0, "mimic-account.change");

    let reordered = api
        .call(
            Method::PUT,
            "/mimic/accounts/order",
            Some(json!({"ids": ["3", "1", "2"]})),
        )
        .await;
    assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.text);
    let fresh = reordered.json();
    assert_eq!(
        pool_of(&fresh)
            .into_iter()
            .map(|(id, _, _)| id)
            .collect::<Vec<_>>(),
        vec!["3", "1", "2"]
    );
    assert_eq!(usage_keys(&fresh), vec!["acct-3", "acct-1", "acct-2"]);
    assert_eq!(
        api.last_audit(),
        (
            "mimic-account.order".to_owned(),
            Some("mimic".to_owned()),
            "ok".to_owned()
        )
    );

    // The order read back afterwards is Mimic's, not a copy overlordd kept.
    let later = api.call(Method::GET, "/usage/status?project=x", None).await;
    assert_eq!(
        pool_of(&later.json())
            .into_iter()
            .map(|(id, _, _)| id)
            .collect::<Vec<_>>(),
        vec!["3", "1", "2"]
    );
}

#[tokio::test]
async fn refusals_answer_the_status_the_panel_shows() {
    let (api, pool) = api(&[("1", "Work")]);
    let unknown = api.call(Method::DELETE, "/mimic/accounts/9", None).await;
    assert_eq!(
        (unknown.status, unknown.error().as_str()),
        (StatusCode::NOT_FOUND, "Mimic: no such account")
    );
    let unfit = api
        .call(
            Method::PATCH,
            "/mimic/accounts/1",
            Some(json!({"enabled": "no"})),
        )
        .await;
    assert_eq!(unfit.status, StatusCode::BAD_REQUEST);
    let blank = api
        .call(
            Method::PATCH,
            "/mimic/accounts/1",
            Some(json!({"label": "   "})),
        )
        .await;
    assert_eq!(
        (blank.status, blank.error().as_str()),
        (StatusCode::BAD_REQUEST, "Mimic: an account needs a name")
    );
    let partial = api
        .call(
            Method::PUT,
            "/mimic/accounts/order",
            Some(json!({"ids": ["1", "9"]})),
        )
        .await;
    assert_eq!(
        (partial.status, partial.error().as_str()),
        (
            StatusCode::BAD_REQUEST,
            "Mimic: the order must name every account once"
        )
    );
    let no_ids = api
        .call(
            Method::PUT,
            "/mimic/accounts/order",
            Some(json!({"ids": []})),
        )
        .await;
    assert_eq!(no_ids.status, StatusCode::BAD_REQUEST);
    assert_eq!(pool.accounts(), vec![account("1", "Work", true)]);
    let empty = api
        .call(
            Method::POST,
            "/mimic/accounts/sign-in/finish",
            Some(json!({"code": ""})),
        )
        .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);

    pool.serve_no_routes();
    let old = api
        .call(
            Method::PATCH,
            "/mimic/accounts/1",
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(old.status, StatusCode::BAD_GATEWAY);
    assert!(
        old.error().contains("serves no account routes"),
        "{}",
        old.text
    );
    let (verb, _, outcome) = api.last_audit();
    assert_eq!(verb, "mimic-account.change");
    assert_ne!(outcome, "ok");
}

#[tokio::test]
async fn without_mimic_every_change_is_a_conflict_to_set_it_up() {
    // The world's home holds no control file and no `mimic.url`: nothing for a change to reach.
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let answer = send(
        &app(deps),
        Method::POST,
        "/api/mimic/accounts/sign-in",
        &As::Session(sign_in(&f.open_db(), T0)),
        None,
    )
    .await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert!(
        answer.error().starts_with("Mimic is not set up"),
        "{}",
        answer.text
    );
}

/// A bearer token, an agent's or the CLI's, changes nothing: it is refused before Mimic is reached, so an agent holding
/// `OVERLORD_TOKEN` cannot add an Anthropic account, switch one off or remove one with its credential.
#[tokio::test]
async fn a_bearer_token_changes_nothing_however_mimic_is_set_up() {
    let (api, pool) = api(&[("1", "Work")]);
    for (method, path, body) in [
        (Method::POST, "/mimic/accounts/sign-in", None),
        (
            Method::POST,
            "/mimic/accounts/sign-in/finish",
            Some(json!({"code": "abc#state-1"})),
        ),
        (
            Method::PATCH,
            "/mimic/accounts/1",
            Some(json!({"enabled": false})),
        ),
        (
            Method::PATCH,
            "/mimic/accounts/1",
            Some(json!({"label": "Mine"})),
        ),
        (
            Method::PUT,
            "/mimic/accounts/order",
            Some(json!({"ids": ["1"]})),
        ),
        (Method::DELETE, "/mimic/accounts/1", None),
    ] {
        let answer = send(
            &api.app,
            method.clone(),
            &format!("/api{path}"),
            &As::Bearer,
            body.map(|b| b.to_string()).as_deref(),
        )
        .await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{method} {path}");
        assert!(
            answer.error().contains("only the user's web session"),
            "{method} {path}: {}",
            answer.text
        );
        // Audited as refused, and Mimic was never asked.
        let (_, _, outcome) = api.last_audit();
        assert_ne!(outcome, "ok", "{method} {path}");
        assert_eq!(
            pool.accounts(),
            vec![account("1", "Work", true)],
            "{method} {path}"
        );
    }
}
