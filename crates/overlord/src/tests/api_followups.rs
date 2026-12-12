//! A todo's follow-ups as API routes: each action forwarded to Vigie (`POST /v1/followups/{id}/{action}`) with what
//! the user sent, from the user's panel session only, audited; and refused while Vigie is off.

use crate::tests::api_support;
use crate::vigie::client::VIGIE_USER_CALLER;

use api_support::{As, Fixture, T0, app, audit_rows, followup, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const P: &str = "project=%2Ftest%2Fworkspace";

struct Api {
    f: Fixture,
    app: Router,
    session: As,
    fake: FakeVigie,
}

fn api() -> Api {
    let f = Fixture::new();
    let fake = f.vigie();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let session = As::Session(sign_in(&f.open_db(), T0));
    Api {
        app: app(deps),
        f,
        session,
        fake,
    }
}

impl Api {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        who: &As,
    ) -> api_support::Answer {
        let text = body.map(|b| b.to_string());
        send(
            &self.app,
            method,
            &format!("/api{path}"),
            who,
            text.as_deref(),
        )
        .await
    }
}

#[tokio::test]
async fn each_action_is_forwarded_with_what_the_user_sent_from_their_session_only_and_is_audited() {
    let a = api();
    for action in ["accept", "send"] {
        a.fake.route(
            "POST",
            &format!("/v1/followups/7/{action}"),
            Answer::json(200, &json!({"followup": followup(), "todo_state": "new"})),
        );
    }
    a.fake.route(
        "POST",
        "/v1/followups/7/draft",
        Answer::json(
            200,
            &json!({"followup": followup(), "target": {"channel": "slack", "msg_id": "m1", "recipient": "Ann"}}),
        ),
    );
    let refused = a
        .call(
            Method::POST,
            &format!("/followups/7/accept?{P}"),
            None,
            &As::Bearer,
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(
        refused.error(),
        "only the user's panel carries out a todo's follow-up"
    );
    assert!(
        a.fake.requests().is_empty(),
        "nothing is forwarded for the bearer"
    );

    let accepted = a
        .call(
            Method::POST,
            &format!("/followups/7/accept?{P}"),
            None,
            &a.session,
        )
        .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.text);
    assert_eq!(accepted.json()["todo_state"], "new");
    assert_eq!(accepted.json()["followup"]["id"], 7);
    let drafted = a
        .call(
            Method::POST,
            &format!("/followups/7/draft?{P}"),
            Some(json!({"answer": "no", "comment": "busy with the release"})),
            &a.session,
        )
        .await;
    assert_eq!(drafted.status, StatusCode::OK, "{}", drafted.text);
    let sent = a
        .call(
            Method::POST,
            &format!("/followups/7/send?{P}"),
            Some(json!({"answer": "no", "body": "Sorry, not this week."})),
            &a.session,
        )
        .await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text);

    let seen: Vec<(String, String, String)> = a
        .fake
        .requests()
        .into_iter()
        .map(|r| (r.method.clone(), r.path.clone(), r.body.clone()))
        .collect();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[0].1, "/v1/followups/7/accept");
    // The user's voice rides with the accept's acknowledgement and with the draft: Vigie holds no copy of it.
    let voice = crate::prompts::voice::DEFAULT;
    assert_eq!(
        serde_json::from_str::<Value>(&seen[0].2).unwrap(),
        json!({"voice": voice})
    );
    assert_eq!(seen[1].1, "/v1/followups/7/draft");
    assert_eq!(
        serde_json::from_str::<Value>(&seen[1].2).unwrap(),
        json!({"answer": "no", "comment": "busy with the release", "voice": voice})
    );
    assert_eq!(seen[2].1, "/v1/followups/7/send");
    assert_eq!(
        serde_json::from_str::<Value>(&seen[2].2).unwrap(),
        json!({"answer": "no", "body": "Sorry, not this week."})
    );
    assert!(
        a.fake
            .requests()
            .iter()
            .all(|r| r.method == "POST" && r.header("vigie-caller") == Some(VIGIE_USER_CALLER))
    );

    let audits: Vec<(String, Option<String>)> = audit_rows(&a.f.open_db())
        .into_iter()
        .map(|(_, verb, target, _, _)| (verb, target))
        .collect();
    assert!(
        audits.contains(&("followup.accept".to_owned(), Some("followup 7".to_owned()))),
        "{audits:?}"
    );
}

#[tokio::test]
async fn a_follow_up_action_is_refused_while_vigie_is_off_and_reaches_no_one() {
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    let session = As::Session(sign_in(&f.open_db(), T0));
    let app = app(deps);
    let answer = send(
        &app,
        Method::POST,
        &format!("/api/followups/7/accept?{P}"),
        &session,
        None,
    )
    .await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert!(
        answer.error().starts_with("to-dos are off"),
        "{}",
        answer.error()
    );
}

#[tokio::test]
async fn a_vigie_refusal_of_a_follow_up_action_reaches_the_panel_as_it_came() {
    let a = api();
    a.fake.route(
        "POST",
        "/v1/followups/7/apply",
        Answer::json(404, &json!({"error": "no such follow-up"})),
    );
    let answer = a
        .call(
            Method::POST,
            &format!("/followups/7/apply?{P}"),
            Some(json!({})),
            &a.session,
        )
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);
    assert_eq!(answer.json()["error"], "no such follow-up");
}
