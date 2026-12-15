//! The routes that forward to Vigie while it is on (design spec §4.3, §10.2 item 1), over the fake Vigie: for each
//! route, the method, path, query and body sent, the bearer and `Vigie-Caller`, Vigie's status and body passed through
//! with `tickets` removed; Overlord's own gates before any forward (web session, `user_only`, access classes, the home
//! workspace's inbox of §12 D17); the 503 when Vigie does not answer; each family refused with "to-dos are off" while
//! Vigie is off; and the hand-off, which runs in Overlord (one route, and the panel's bulk action).

use crate::tests::api_support;
use crate::vigie::client::VIGIE_USER_CALLER;

use std::sync::Arc;

use crate::api::ApiDeps;
use crate::config::daemon::DaemonFile;
use crate::notice::RecordingNotify;
use crate::store::tokens::mint_session_token;
use crate::vigie::config;
use api_support::{As, Fixture, KEY, Session, T0, TOKEN, app, audit_rows, get, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use overlord_core::http::HttpRoute;
use overlord_testkit::fake_origin;
use overlord_testkit::fake_vigie::{Answer, FakeVigie, Recorded};
use serde_json::{Value, json};
use tower::ServiceExt as _;

/// The token overlordd carries to Vigie.
const VIGIE_TOKEN: &str = "vigie-service-token-2";
/// The workspace in a query.
const P: &str = "project=%2Ftest%2Fworkspace";

/// `vigie.enabled` on, `vigie.url` at `fake`, the service token written.
fn wire(f: &Fixture, fake: &FakeVigie) {
    let file = DaemonFile::of(&f.env);
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    file.write(config::ENABLED_SETTING, "on").unwrap();
    config::write_token(&f.env, VIGIE_TOKEN).unwrap();
    fake.require_token(VIGIE_TOKEN);
}

/// `value` as Vigie answers it: every to-do (an object with `subjects`) also carries its `tickets`.
pub fn ticketed(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out: serde_json::Map<String, Value> =
                map.iter().map(|(k, v)| (k.clone(), ticketed(v))).collect();
            if out.contains_key("subjects") {
                out.insert(
                    "tickets".into(),
                    json!([{"workspace": "/other", "slug": "fix-it", "closed": false}]),
                );
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(ticketed).collect()),
        other => other.clone(),
    }
}

/// A follow-up as Overlord's contract has it.
fn followup() -> Value {
    json!({
        "id": 7, "todo_id": "a1", "kind": "decision",
        "target": {"channel": "slack", "msg_id": "m1", "permalink": null, "sender": "Ann", "msg_ts": 1.0, "chat": null},
        "decision": null, "calendar": null, "commitment": null, "state": "ready",
        "answer": "yes", "draft": "Yes.", "comment": null, "event_id": null, "current": null, "scout": null,
        "dispatched_ts": null, "result": null, "error": null, "created_ts": 1.0, "updated_ts": 2.0
    })
}

/// A to-do as Overlord's routes answer it (Vigie's, without `tickets`).
fn todo_json(id: &str) -> Value {
    json!({
        "id": id, "title": "Answer Ann", "text": "Ann asks for the figures", "source": "panel",
        "sources": [], "subjects": [], "state": "new", "level": "NONE", "postponed_until": null, "note": "",
        "recorded_by": "panel", "created_ts": T0, "state_ts": T0, "seen_ts": null, "channel": "panel",
        "cited_ts": null, "band": "needs", "unseen": true, "commitment": null, "due_ts": null
    })
}

/// A to-do as the Inbox lists it: with its follow-ups.
fn listed_json(id: &str) -> Value {
    let mut todo = todo_json(id);
    todo["followups"] = json!([]);
    todo
}

/// A to-do as `POST /todos/{id}/investigate` answers it: the fields a to-do has before the panel's reading.
fn investigating_json(id: &str) -> Value {
    let mut todo = todo_json(id);
    for field in [
        "channel",
        "cited_ts",
        "band",
        "unseen",
        "commitment",
        "due_ts",
    ] {
        todo.as_object_mut().unwrap().remove(field);
    }
    todo
}

/// A world with the fake Vigie wired in, and the notices to the main session recorded.
struct World {
    f: Fixture,
    app: Router,
    fake: FakeVigie,
    session: Session,
    told: Arc<RecordingNotify>,
    /// The to-do's id.
    id: String,
    /// As Vigie answers them, but for `tickets`: a todos page, the ids, the to-do listed, the to-do.
    page: Value,
    ids: Value,
    listed: Value,
    todo: Value,
}

fn world() -> World {
    let f = Fixture::new();
    let db = f.open_db();
    let told = Arc::<RecordingNotify>::default();
    let mut swarm = f.swarm(T0);
    swarm.notify = Arc::<RecordingNotify>::clone(&told);
    let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
    let mut deps = ApiDeps::new(swarm, Arc::new(f.rpc.clone()), TOKEN, nodes);
    deps.web = Some(Fixture::web());
    let session = sign_in(&db, T0);
    let app = app(deps);
    let id = "01JAB12CD".to_owned();
    let todo = todo_json(&id);
    let fake = FakeVigie::start(&f.env);
    wire(&f, &fake);
    World {
        f,
        app,
        fake,
        session,
        told,
        page: json!({
            "items": [listed_json(&id)], "total": 1,
            "counts": {"band": {"needs": 1}, "age": {}, "source": {"panel": 1}, "level": {"NONE": 1},
                       "state": {"new": 1}, "commitment": {}},
            "summary": {"bands": {"needs": 1}, "unseen_needs": 1},
            "next_cursor": null
        }),
        ids: json!([{"id": id.clone(), "state": "new", "postponed_until": null, "level": "NONE"}]),
        listed: listed_json(&id),
        todo,
        id,
    }
}

impl World {
    async fn call(
        &self,
        method: Method,
        path: &str,
        who: &As,
        body: Option<&Value>,
    ) -> api_support::Answer {
        let body = body.map(Value::to_string);
        send(&self.app, method, path, who, body.as_deref()).await
    }

    fn user(&self) -> As {
        As::Session(self.session.clone())
    }

    /// `session`'s client token, as at its spawn.
    fn token(&self, session: &str) -> As {
        let token = mint_session_token(&self.f.open_db(), KEY, session, 1.0).unwrap();
        As::Header(format!("Bearer {token}"))
    }

    /// The one request Vigie received since the last call.
    fn only(&self, before: usize) -> Recorded {
        let after = self.fake.requests();
        assert_eq!(after.len(), before + 1, "{:#?}", &after[before..]);
        after.into_iter().last().unwrap()
    }
}

/// One forwarded route: what overlordd is asked, what it must send Vigie, what Vigie answers and what overlordd answers.
struct Case {
    method: Method,
    path: String,
    who: As,
    body: Option<Value>,
    vigie: (&'static str, String),
    query: Vec<(&'static str, &'static str)>,
    sent: Option<Value>,
    answer: Value,
    expected: Value,
}

/// `value` with every number as a float: Vigie writes `1800000000.0` where overlordd's own JSON writes `1800000000`.
fn norm(value: &Value) -> Value {
    match value {
        Value::Number(n) => n
            .as_f64()
            .and_then(serde_json::Number::from_f64)
            .map_or_else(|| value.clone(), Value::Number),
        Value::Array(items) => Value::Array(items.iter().map(norm).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
        }
        other => other.clone(),
    }
}

fn sorted(mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs.sort();
    pairs
}

async fn check(w: &World, case: Case) {
    let route = format!("{} {}", case.method, case.path);
    w.fake
        .push(case.vigie.0, &case.vigie.1, Answer::json(200, &case.answer));
    let before = w.fake.requests().len();
    let answer = w
        .call(case.method, &case.path, &case.who, case.body.as_ref())
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{route}: {}", answer.text);
    assert_eq!(norm(&answer.json()), norm(&case.expected), "{route}");
    let sent = w.only(before);
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        (case.vigie.0, case.vigie.1.as_str()),
        "{route}"
    );
    let want: Vec<(String, String)> = case
        .query
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    assert_eq!(sorted(sent.query_pairs()), sorted(want), "{route}: query");
    crate::tests::vigie_contract::assert_sent_fits(&sent.method, &sent.path, &sent.raw);
    assert_eq!(
        sent.header("authorization"),
        Some(format!("Bearer {VIGIE_TOKEN}").as_str()),
        "{route}"
    );
    assert_eq!(
        sent.header("vigie-caller"),
        Some(VIGIE_USER_CALLER),
        "{route}"
    );
    match case.sent {
        Some(body) => {
            assert_eq!(sent.json(), body, "{route}: body");
            assert_eq!(
                sent.header("content-type"),
                Some("application/json"),
                "{route}"
            );
        }
        None => assert_eq!(sent.body, "", "{route}: no body"),
    }
}

#[tokio::test]
async fn every_todo_route_forwards_its_request_and_passes_vigie_s_answer_through_without_tickets() {
    let w = world();
    let id = w.id.clone();
    let todo_path = |tail: &str| format!("/api/todos/{id}{tail}?{P}");
    let v1 = |tail: &str| format!("/v1/todos/{id}{tail}");
    let viewer = vec![("viewer", KEY)];
    let cases = vec![
        Case {
            method: Method::GET,
            path: format!("/api/todos?{P}&band=needs,hand&q=figures&sort=-age&limit=10&offset=5"),
            who: As::Bearer,
            body: None,
            vigie: ("GET", "/v1/todos".into()),
            query: vec![
                ("band", "needs,hand"),
                ("q", "figures"),
                ("viewer", KEY),
                ("sort", "-age"),
                ("limit", "10"),
                ("offset", "5"),
            ],
            sent: None,
            answer: ticketed(&w.page),
            expected: w.page.clone(),
        },
        Case {
            method: Method::GET,
            path: format!("/api/todos/ids?{P}&state=new"),
            who: As::Bearer,
            body: None,
            vigie: ("GET", "/v1/todos/ids".into()),
            query: vec![("state", "new"), ("viewer", KEY)],
            sent: None,
            answer: w.ids.clone(),
            expected: w.ids.clone(),
        },
        Case {
            method: Method::GET,
            path: todo_path(""),
            who: As::Bearer,
            body: None,
            vigie: ("GET", v1("")),
            query: viewer.clone(),
            sent: None,
            answer: ticketed(&w.listed),
            expected: w.listed.clone(),
        },
        Case {
            method: Method::POST,
            path: format!("/api/todos/send?{P}"),
            who: As::Bearer,
            body: Some(json!({"title": "Call Bob", "text": "about the figures"})),
            vigie: ("POST", "/v1/todos".into()),
            query: viewer.clone(),
            sent: Some(
                json!({"title": "Call Bob", "text": "about the figures", "source": "panel", "recorded_by": "panel"}),
            ),
            answer: ticketed(&w.todo),
            expected: w.todo.clone(),
        },
        Case {
            method: Method::POST,
            path: todo_path("/state"),
            who: As::Bearer,
            body: Some(json!({"state": "ask", "note": "which figures?"})),
            vigie: ("POST", v1("/state")),
            query: viewer.clone(),
            sent: Some(json!({"state": "ask", "note": "which figures?"})),
            answer: ticketed(&w.todo),
            expected: w.todo.clone(),
        },
        Case {
            method: Method::POST,
            path: todo_path("/level"),
            who: As::Bearer,
            body: Some(json!({"level": "HIGH"})),
            vigie: ("POST", v1("/level")),
            query: viewer.clone(),
            sent: Some(json!({"level": "HIGH"})),
            answer: ticketed(&w.todo),
            expected: w.todo.clone(),
        },
        Case {
            method: Method::POST,
            path: todo_path("/postpone"),
            who: As::Bearer,
            body: Some(json!({"window": "1d"})),
            vigie: ("POST", v1("/postpone")),
            query: viewer.clone(),
            sent: Some(json!({"window": "1d"})),
            answer: ticketed(&w.todo),
            expected: w.todo.clone(),
        },
        Case {
            method: Method::POST,
            path: todo_path("/undo"),
            who: As::Bearer,
            body: None,
            vigie: ("POST", v1("/undo")),
            query: viewer.clone(),
            sent: None,
            answer: ticketed(&w.todo),
            expected: w.todo.clone(),
        },
        Case {
            method: Method::POST,
            path: format!("/api/todos/seen?{P}"),
            who: w.user(),
            body: Some(json!({"ids": [id]})),
            vigie: ("POST", "/v1/todos/seen".into()),
            query: vec![],
            sent: Some(json!({"ids": [id]})),
            answer: json!({"seen": 1}),
            expected: json!({"seen": 1}),
        },
    ];
    for case in cases {
        check(&w, case).await;
    }
    // Each action is audited, its detail the state, the window or the id.
    let rows = audit_rows(&w.f.open_db());
    let details: Vec<(String, Option<String>)> = rows
        .iter()
        .take(3)
        .map(|(_, verb, _, _, detail)| (verb.clone(), detail.clone()))
        .collect();
    assert_eq!(
        details,
        [
            ("todo.seen".to_owned(), Some(String::new())),
            ("todo.undo".to_owned(), Some(String::new())),
            ("todo.postpone".to_owned(), Some("1d".to_owned())),
        ]
    );
}

/// A bulk answer as Vigie writes it: every id applied but the fourth, a refused one.
fn bulk_answer(w: &World, ids: &[String]) -> Value {
    let results: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            if i == 3 {
                json!({"id": id, "ok": false, "status": 404, "error": format!("no todo {id}")})
            } else {
                let mut todo = w.todo.clone();
                todo["id"] = json!(id);
                json!({"id": id, "ok": true, "todo": ticketed(&todo)})
            }
        })
        .collect();
    json!({ "results": results })
}

#[tokio::test]
async fn bulk_spends_one_token() {
    let w = world();
    let ids: Vec<String> = (0..150).map(|n| format!("t{n:03}")).collect();
    w.fake.push(
        "POST",
        "/v1/todos/bulk",
        Answer::json(200, &bulk_answer(&w, &ids)),
    );
    let before = w.fake.requests().len();
    // A fresh session's action bucket holds 60 tokens: 150 calls of one id would be refused past the sixtieth.
    let body = json!({"action": "postpone", "ids": ids, "window": "1d"});
    let answer = w
        .call(
            Method::POST,
            &format!("/api/todos/bulk?{P}"),
            &w.user(),
            Some(&body),
        )
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let results = answer.json()["results"].as_array().unwrap().clone();
    assert_eq!(results.len(), 150);
    assert_eq!(
        results
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        ids
    );
    assert!(results[3]["error"].as_str().unwrap().contains("t003"));
    assert!(
        !answer.text.contains("tickets"),
        "Vigie's tickets are not Overlord's contract"
    );

    let sent = w.only(before);
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("POST", "/v1/todos/bulk")
    );
    assert_eq!(sent.query_pairs(), [("viewer".to_owned(), KEY.to_owned())]);
    assert_eq!(sent.json(), body);
    assert_eq!(sent.header("vigie-caller"), Some(VIGIE_USER_CALLER));
    crate::tests::vigie_contract::assert_sent_fits(&sent.method, &sent.path, &sent.raw);

    // One audit row per id, as `todo.postpone` writes one: Vigie's refusal is the id's own.
    let rows = audit_rows(&w.f.open_db());
    assert_eq!(rows.len(), 150, "{rows:?}");
    assert!(
        rows.iter()
            .all(|(_, verb, _, _, _)| verb == "todo.postpone")
    );
    let refused: Vec<_> = rows.iter().filter(|r| r.3 == "refused").collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].2.as_deref(), Some("todo t003"));
    assert_eq!(refused[0].4.as_deref(), Some("no todo t003"));
    let applied = rows
        .iter()
        .find(|r| r.3 == "ok")
        .and_then(|r| r.4.as_deref());
    assert_eq!(applied, Some("1d"));

    // Within one workspace's and Vigie's limits: more ids than a hand-off takes never leaves Overlord.
    let many: Vec<String> = (0..21).map(|n| format!("h{n}")).collect();
    let before = w.fake.requests().len();
    let refused = w
        .call(
            Method::POST,
            &format!("/api/todos/bulk?{P}"),
            &w.user(),
            Some(&json!({"action": "hand-off", "ids": many})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.text);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test]
async fn follow_ups_icons_and_allowlists_forward_as_user() {
    let w = world();
    let fu = |action: &str| format!("/api/followups/7/{action}?{P}");
    let v1 = |action: &str| format!("/v1/followups/7/{action}");
    let draft = json!({"followup": followup(), "target": {"channel": "slack", "msg_id": "m1", "recipient": "Ann"}});
    let answered = json!({"followup": followup(), "todo_state": "done"});
    let mut cases: Vec<Case> = [
        (
            "draft",
            Some(json!({"answer": "yes", "comment": "short"})),
            draft,
        ),
        (
            "send",
            Some(json!({"answer": "no", "body": "Not this week."})),
            answered.clone(),
        ),
        ("accept", None, answered),
        ("lookup", None, followup()),
        ("apply", Some(json!({"notify": true})), followup()),
        ("dismiss", None, followup()),
    ]
    .into_iter()
    .map(|(action, body, answer)| Case {
        method: Method::POST,
        path: fu(action),
        who: w.user(),
        // A draft, and an accept's acknowledgement, carry the user's voice text.
        sent: match action {
            "draft" => body
                .clone()
                .map(|b| json!({"answer": b["answer"], "comment": b["comment"], "voice": crate::prompts::voice::DEFAULT})),
            "accept" => Some(json!({"voice": crate::prompts::voice::DEFAULT})),
            _ => body.clone(),
        },
        body,
        vigie: ("POST", v1(action)),
        query: vec![],
        expected: answer.clone(),
        answer,
    })
    .collect();
    cases.push(Case {
        method: Method::GET,
        path: format!("/api/sources/icons?{P}"),
        who: As::Bearer,
        body: None,
        vigie: ("GET", "/v1/sources/icons".into()),
        query: vec![],
        sent: None,
        answer: json!({"icons": [{"source": "slack", "url": "/v1/sources/slack/icon?v=ab12"}]}),
        expected: json!({"icons": [{"source": "slack", "url": format!("/api/sources/slack/icon?{P}&v=ab12")}]}),
    });
    cases.push(Case {
        method: Method::DELETE,
        path: format!("/api/sources/slack/icon?{P}"),
        who: As::Bearer,
        body: None,
        vigie: ("DELETE", "/v1/sources/slack/icon".into()),
        query: vec![],
        sent: None,
        answer: json!({"source": "slack", "url": null}),
        expected: json!({"source": "slack", "url": null}),
    });
    cases.push(Case {
        method: Method::GET,
        path: "/api/settings/allowlists/whatsapp".into(),
        who: w.user(),
        body: None,
        vigie: ("GET", "/v1/allowlists/whatsapp".into()),
        query: vec![],
        sent: None,
        answer: json!({"selected": [{"id": "c1", "label": "Ann"}], "available": [], "error": null}),
        expected: json!({"selected": [{"id": "c1", "label": "Ann"}], "available": [], "error": null}),
    });
    for case in cases {
        check(&w, case).await;
    }
}

#[tokio::test]
async fn an_icon_goes_to_vigie_as_its_bytes_and_comes_back_as_vigie_sent_it() {
    let w = world();
    // A PNG's signature and a few bytes: not UTF-8, so a lossy pass would show.
    let png: Vec<u8> = [
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00, 0xfe,
    ]
    .to_vec();
    let upload = json!({"mimeType": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(&png)});
    w.fake.push(
        "PUT",
        "/v1/sources/gmail-work/icon",
        Answer::json(
            200,
            &json!({"source": "gmail-work", "url": "/v1/sources/gmail-work/icon?v=cafe"}),
        ),
    );
    let before = w.fake.requests().len();
    let stored = w
        .call(
            Method::PUT,
            &format!("/api/sources/gmail-work/icon?{P}"),
            &As::Bearer,
            Some(&upload),
        )
        .await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.text);
    assert_eq!(
        stored.json(),
        json!({"source": "gmail-work", "url": format!("/api/sources/gmail-work/icon?{P}&v=cafe")})
    );
    let sent = w.only(before);
    assert_eq!(sent.raw, png);
    crate::tests::vigie_contract::assert_sent_fits(&sent.method, &sent.path, &sent.raw);
    assert_eq!(sent.header("content-type"), Some("image/png"));
    assert_eq!(sent.header("vigie-caller"), Some(VIGIE_USER_CALLER));

    // The read: the bytes, their type, the cache and the etag as Vigie set them; the `v` and the etag sent on.
    w.fake.push(
        "GET",
        "/v1/sources/gmail-work/icon",
        Answer::bytes(200, "image/png", png.clone())
            .header("etag", "\"cafe\"")
            .header("cache-control", "private, max-age=31536000, immutable")
            .header("x-content-type-options", "nosniff")
            .header("content-security-policy", "sandbox"),
    );
    let read = send(
        &w.app,
        Method::GET,
        &format!("/api/sources/gmail-work/icon?{P}&v=cafe"),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.header("content-type"), Some("image/png"));
    assert_eq!(read.header("etag"), Some("\"cafe\""));
    assert_eq!(
        read.header("cache-control"),
        Some("private, max-age=31536000, immutable")
    );
    assert_eq!(read.header("content-security-policy"), Some("sandbox"));
    assert_eq!(
        read.text.as_bytes(),
        String::from_utf8_lossy(&png).as_bytes()
    );
    let asked = w.fake.requests_to("GET", "/v1/sources/gmail-work/icon");
    assert_eq!(
        asked.last().unwrap().query_pairs(),
        [("v".to_owned(), "cafe".to_owned())]
    );

    // Too large or not a picture: refused before Vigie hears of it, by today's checks.
    let before = w.fake.requests().len();
    let svg = json!({"mimeType": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(b"<svg/>")});
    let refused = w
        .call(
            Method::PUT,
            &format!("/api/sources/gmail-work/icon?{P}"),
            &As::Bearer,
            Some(&svg),
        )
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.text);
    assert_eq!(w.fake.requests().len(), before);
    // Over 512 KiB, or a body past the route's cap: 413, as today, before Vigie.
    let big = json!({"mimeType": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(vec![0u8; 600 * 1024])});
    let large = w
        .call(
            Method::PUT,
            &format!("/api/sources/gmail-work/icon?{P}"),
            &As::Bearer,
            Some(&big),
        )
        .await;
    assert_eq!(
        large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        large.text
    );
    let huge = json!({"title": "x".repeat(200 * 1024), "text": "y"});
    let capped = w
        .call(
            Method::POST,
            &format!("/api/todos/send?{P}"),
            &As::Bearer,
            Some(&huge),
        )
        .await;
    assert_eq!(
        capped.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        capped.text
    );
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test]
async fn an_icon_s_bytes_pass_through_unchanged_whatever_they_hold() {
    let w = world();
    let png: Vec<u8> = (0..=255u8).collect();
    w.fake.push(
        "GET",
        "/v1/sources/slack/icon",
        Answer::bytes(200, "image/webp", png.clone()),
    );
    let req = axum::http::Request::builder()
        .uri(format!("/api/sources/slack/icon?{P}"))
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("if-none-match", "\"old\"")
        .body(axum::body::Body::empty())
        .unwrap();
    let mut req = req;
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            50_000,
        ))));
    let res = w.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), png.as_slice());
    let asked = w.fake.requests_to("GET", "/v1/sources/slack/icon");
    assert_eq!(
        asked.last().unwrap().header("if-none-match"),
        Some("\"old\"")
    );
    // A 304 and Vigie's 404 come back as they are.
    w.fake.push(
        "GET",
        "/v1/sources/slack/icon",
        Answer::text(304, "").header("etag", "\"old\""),
    );
    let unchanged = send(
        &w.app,
        Method::GET,
        &format!("/api/sources/slack/icon?{P}"),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(unchanged.status, StatusCode::NOT_MODIFIED);
    w.fake.push(
        "DELETE",
        "/v1/sources/slack/icon",
        Answer::json(404, &json!({"error": "no icon stored for slack"})),
    );
    let gone = send(
        &w.app,
        Method::DELETE,
        &format!("/api/sources/slack/icon?{P}"),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(
        (gone.status, gone.error()),
        (StatusCode::NOT_FOUND, "no icon stored for slack".to_owned())
    );
}

#[tokio::test]
async fn a_todos_page_from_a_vigie_without_next_cursor_is_the_last_page() {
    let w = world();
    let mut older = ticketed(&w.page);
    older.as_object_mut().unwrap().remove("next_cursor");
    w.fake.route("GET", "/v1/todos", Answer::json(200, &older));
    let answer = get(&w.app, &format!("/api/todos?{P}")).await;
    assert_eq!(answer.json()["next_cursor"], Value::Null, "{}", answer.text);
    // A cursor Vigie did name is kept.
    older["next_cursor"] = json!("c2");
    w.fake.route("GET", "/v1/todos", Answer::json(200, &older));
    let answer = get(&w.app, &format!("/api/todos?{P}")).await;
    assert_eq!(answer.json()["next_cursor"], "c2");
}

#[tokio::test]
async fn get_api_todos_equals_vigie_s_body_without_tickets_and_errors_pass_through() {
    let w = world();
    let vigie = ticketed(&w.page);
    assert_ne!(vigie, w.page);
    w.fake.route("GET", "/v1/todos", Answer::json(200, &vigie));
    let answer = get(&w.app, &format!("/api/todos?{P}")).await;
    let mut expected = vigie.clone();
    crate::vigie::forward::strip_tickets(&mut expected);
    assert_eq!(norm(&answer.json()), norm(&expected));
    assert!(!answer.text.contains("\"tickets\""));
    // Vigie's refusal, status and words, as it gave them.
    w.fake.push(
        "GET",
        "/v1/todos",
        Answer::json(400, &json!({"error": "unknown band soon"})),
    );
    let bad = get(&w.app, &format!("/api/todos?{P}&band=soon")).await;
    assert_eq!(
        (bad.status, bad.error()),
        (StatusCode::BAD_REQUEST, "unknown band soon".to_owned())
    );
    w.fake.push(
        "POST",
        &format!("/v1/todos/{}/undo", w.id),
        Answer::json(409, &json!({"error": "nothing to undo"})),
    );
    let refused = w
        .call(
            Method::POST,
            &format!("/api/todos/{}/undo?{P}", w.id),
            &As::Bearer,
            None,
        )
        .await;
    assert_eq!(
        (refused.status, refused.error()),
        (StatusCode::CONFLICT, "nothing to undo".to_owned())
    );
    let (_, verb, _, outcome, _) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!((verb.as_str(), outcome.as_str()), ("todo.undo", "refused"));
    // An unknown workspace is overlordd's 404, before Vigie.
    let before = w.fake.requests().len();
    let none = get(&w.app, "/api/todos?project=%2Fnowhere").await;
    assert_eq!(none.status, StatusCode::NOT_FOUND, "{}", none.text);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test]
async fn vigie_silent_is_overlord_s_own_503_naming_where_it_was_asked() {
    let w = world();
    // A port nothing listens on.
    let closed = {
        let closed = fake_origin();
        w.f.env.http_routes().serve(&closed, HttpRoute::Refused);
        closed
    };
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, &closed)
        .unwrap();
    let id = w.id.clone();
    for (method, path, who, body) in [
        (Method::GET, format!("/api/todos?{P}"), As::Bearer, None),
        (
            Method::GET,
            format!("/api/todos/{id}?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::POST,
            format!("/api/todos/{id}/level?{P}"),
            As::Bearer,
            Some(json!({"level": "LOW"})),
        ),
        (
            Method::POST,
            format!("/api/followups/7/dismiss?{P}"),
            w.user(),
            None,
        ),
        (
            Method::GET,
            format!("/api/sources/icons?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::GET,
            format!("/api/sources/slack/icon?{P}"),
            As::Bearer,
            None,
        ),
    ] {
        let answer = w.call(method.clone(), &path, &who, body.as_ref()).await;
        assert_eq!(
            answer.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {path}: {}",
            answer.text
        );
        let said = answer.error();
        assert!(
            said.starts_with(&format!("Vigie unreachable at {closed}: ")),
            "{path}: {said}"
        );
    }
    // No address at all: the same 503, saying what is missing.
    DaemonFile::of(&w.f.env)
        .write(config::URL_SETTING, "")
        .unwrap();
    let unset = get(&w.app, &format!("/api/todos?{P}")).await;
    assert_eq!(unset.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        unset.error(),
        "Vigie is not configured: vigie.url is not set"
    );
}

#[tokio::test]
async fn gates_run_before_any_forward() {
    let w = world();
    let id = w.id.clone();
    let before = w.fake.requests().len();
    // No credential: 401 before anything.
    let nobody = w
        .call(Method::GET, &format!("/api/todos?{P}"), &As::Nobody, None)
        .await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    // the user's panel alone (`user_only`): the bearer is refused in today's words.
    for (method, path, body, words) in [
        (
            Method::POST,
            format!("/api/todos/seen?{P}"),
            Some(json!({"ids": [id]})),
            "only the user's panel marks a todo seen: no CLI verb does",
        ),
        (
            Method::POST,
            format!("/api/followups/7/accept?{P}"),
            None,
            "only the user's panel carries out a todo's follow-up",
        ),
        (
            Method::POST,
            format!("/api/followups/7/draft?{P}"),
            Some(json!({"answer": "yes"})),
            "only the user's panel carries out a todo's follow-up",
        ),
        (
            Method::GET,
            "/api/settings/allowlists/slack".to_owned(),
            None,
            "the allowlists' chat names show only in the user's signed-in browser",
        ),
    ] {
        let refused = w.call(method, &path, &As::Bearer, body.as_ref()).await;
        assert_eq!(
            (refused.status, refused.error()),
            (StatusCode::CONFLICT, words.to_owned()),
            "{path}"
        );
    }
    // A session's token opens its verbs and the allowlisted reads only: a to-do's write is refused at the gate.
    let ann = w.token("Ann");
    for (method, path) in [
        (Method::POST, format!("/api/todos/{id}/state?{P}")),
        (Method::GET, format!("/api/todos/{id}?{P}")),
        (Method::GET, format!("/api/sources/icons?{P}")),
    ] {
        let refused = w
            .call(method, &path, &ann, Some(&json!({"state": "done"})))
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(w.fake.requests().len(), before, "nothing reached Vigie");
}

#[tokio::test]
async fn the_inbox_is_read_by_the_user_and_the_home_workspace_s_sessions_only() {
    let w = world();
    w.fake
        .route("GET", "/v1/todos", Answer::json(200, &ticketed(&w.page)));
    // No home set: the host's oldest workspace, this one, is home and its sessions read.
    assert_eq!(get_as(&w, &w.token("Ann")).await.status, StatusCode::OK);
    // The home workspace is another one: this workspace's sessions see no inbox.
    DaemonFile::of(&w.f.env)
        .write(config::HOME_SETTING, "/perso/overlord")
        .unwrap();
    let before = w.fake.requests().len();
    let refused = get_as(&w, &w.token("Ann")).await;
    assert_eq!(
        (refused.status, refused.error()),
        (
            StatusCode::CONFLICT,
            "the inbox belongs to /perso/overlord's sessions".to_owned()
        )
    );
    assert_eq!(w.fake.requests().len(), before);
    // The user (bearer or web session) reads from any workspace.
    assert_eq!(get_as(&w, &As::Bearer).await.status, StatusCode::OK);
    assert_eq!(get_as(&w, &w.user()).await.status, StatusCode::OK);
    // This workspace made home: its sessions read, each named as itself, the main session as the main.
    DaemonFile::of(&w.f.env)
        .write(config::HOME_SETTING, KEY)
        .unwrap();
    for (session, caller) in [
        ("Ann", "session:Ann@/test/workspace"),
        ("Lead", "main@/test/workspace"),
    ] {
        let read = get_as(&w, &w.token(session)).await;
        assert_eq!(read.status, StatusCode::OK, "{session}: {}", read.text);
        assert_eq!(norm(&read.json()), norm(&w.page));
        let sent = w.fake.requests().into_iter().last().unwrap();
        assert_eq!(sent.header("vigie-caller"), Some(caller));
    }
}

async fn get_as(w: &World, who: &As) -> api_support::Answer {
    w.call(Method::GET, &format!("/api/todos?{P}"), who, None)
        .await
}

/// Every forwarded family, one route each (and the hand-off, which Vigie's state write sits behind): the method, the
/// path, who asks and the body.
fn families(w: &World) -> Vec<(Method, String, As, Option<Value>)> {
    let id = &w.id;
    vec![
        (Method::GET, format!("/api/todos?{P}"), As::Bearer, None),
        (Method::GET, format!("/api/todos/ids?{P}"), As::Bearer, None),
        (
            Method::GET,
            format!("/api/todos/{id}?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::POST,
            format!("/api/todos/{id}/state?{P}"),
            As::Bearer,
            Some(json!({"state": "done"})),
        ),
        (
            Method::POST,
            format!("/api/todos/send?{P}"),
            As::Bearer,
            Some(json!({"title": "Call Bob", "text": "about the figures"})),
        ),
        (
            Method::POST,
            format!("/api/todos/{id}/investigate?{P}"),
            w.user(),
            None,
        ),
        (
            Method::POST,
            format!("/api/todos/{id}/hand-off?{P}"),
            w.user(),
            None,
        ),
        (
            Method::POST,
            format!("/api/todos/bulk?{P}"),
            w.user(),
            Some(json!({"action": "postpone", "ids": [id], "window": "1d"})),
        ),
        (
            Method::POST,
            format!("/api/todos/seen?{P}"),
            w.user(),
            Some(json!({"ids": [id]})),
        ),
        (
            Method::POST,
            format!("/api/followups/7/dismiss?{P}"),
            w.user(),
            None,
        ),
        (
            Method::GET,
            format!("/api/sources/icons?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::GET,
            format!("/api/sources/slack/icon?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::DELETE,
            format!("/api/sources/slack/icon?{P}"),
            As::Bearer,
            None,
        ),
        (
            Method::GET,
            "/api/settings/allowlists/whatsapp".to_owned(),
            w.user(),
            None,
        ),
    ]
}

#[tokio::test]
async fn while_vigie_is_off_every_forwarded_family_is_refused_in_the_to_dos_are_off_words_and_nothing_is_sent()
 {
    let w = world();
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    for (method, path, who, body) in families(&w) {
        let answer = w.call(method.clone(), &path, &who, body.as_ref()).await;
        assert_eq!(
            answer.status,
            StatusCode::CONFLICT,
            "{method} {path}: {}",
            answer.text
        );
        assert!(
            answer
                .error()
                .starts_with("to-dos are off: Vigie holds them"),
            "{method} {path}: {}",
            answer.text
        );
    }
    // A bulk hand-off answers per id: each refused in the same words, none told.
    let bulk = w
        .call(
            Method::POST,
            &format!("/api/todos/bulk?{P}"),
            &w.user(),
            Some(&json!({"action": "hand-off", "ids": [w.id, "other"]})),
        )
        .await;
    assert_eq!(bulk.status, StatusCode::OK, "{}", bulk.text);
    for result in bulk.json()["results"].as_array().unwrap() {
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["status"], 409, "{result}");
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .starts_with("to-dos are off"),
            "{result}"
        );
    }
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());
    assert_eq!(w.told.sent.lock().unwrap().len(), 0, "nobody was told");
    // Turned on, the same read goes through.
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    w.fake
        .route("GET", "/v1/todos", Answer::json(200, &ticketed(&w.page)));
    assert_eq!(get_as(&w, &As::Bearer).await.status, StatusCode::OK);
    // A session's read of a workspace that is not Vigie's home gets the inbox's own refusal while it is off too.
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let before = w.fake.requests().len();
    let ann = get_as(&w, &w.token("Ann")).await;
    assert_ne!(ann.status, StatusCode::OK, "{}", ann.text);
    assert_eq!(w.fake.requests().len(), before);
}

// ── snapshot: scouts and schedules (design spec §4.9) ───────────────────────────────────────────────────────────────

/// Overlord's own cron rows of the workspace: one that is its own, and two named as the schedules Vigie owns.
fn seed_crons(w: &World) {
    let db = w.f.open_db();
    for (name, schedule, action) in [
        ("scout-scan:slack", "0 8-21 * * *", "backup.run"),
        ("notify-sync", "*/10 * * * *", "backup.run"),
        ("supervisor-pass", "* * * * *", "supervisor.pass"),
    ] {
        db.conn()
            .execute(
                "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts) VALUES (?,?,?,?,?,?,?,?)",
                rusqlite::params![KEY, name, schedule, action, "{}", 1, T0, T0],
            )
            .unwrap();
    }
}

/// `GET /api/snapshot`'s `status.scouts`, `crons` and `sections.todos`.
async fn snapshot_parts(w: &World) -> (Value, Value, Value) {
    let answer = get(&w.app, &format!("/api/snapshot?{P}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let snapshot = answer.json();
    (
        snapshot["status"]["scouts"].clone(),
        snapshot["crons"].clone(),
        snapshot["sections"]["todos"].clone(),
    )
}

fn names(crons: &Value) -> Vec<&str> {
    crons
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect()
}

fn schedule_of<'v>(crons: &'v Value, name: &str) -> &'v str {
    crons
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()["schedule"]
        .as_str()
        .unwrap()
}

#[tokio::test]
async fn snapshot_scouts_and_crons() {
    let w = world();
    seed_crons(&w);

    // While Vigie is off the snapshot is Overlord's own, the to-do section is off, and Vigie is not asked.
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let (scouts, local, todos) = snapshot_parts(&w).await;
    assert_eq!(scouts, Value::Null);
    assert_eq!(todos, json!(false));
    assert_eq!(
        names(&local),
        ["notify-sync", "scout-scan:slack", "supervisor-pass"]
    );
    assert_eq!(schedule_of(&local, "scout-scan:slack"), "0 8-21 * * *");
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());

    // While it is on the scouts and the two schedules are Vigie's, each shown once, in place of Overlord's copies.
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "on")
        .unwrap();
    let vigie_scouts = json!([{
        "source": "slack",
        "next_scan": "2027-01-15T09:00:00Z",
        "run": {"at": "2027-01-15T07:00:00Z", "detail": null, "phase": "done"},
        "scan_start_ts": "2027-01-15T07:00:00Z",
        "scan_end_ts": "2027-01-15T07:00:09Z",
    }]);
    let vigie_row = |name: &str, schedule: &str| {
        let mut row = local
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()
            .clone();
        row["schedule"] = json!(schedule);
        row
    };
    let mut backup = vigie_row("supervisor-pass", "0 3 * * *");
    backup["name"] = json!("vigie.backup");
    let vigie_crons = json!([
        vigie_row("notify-sync", "*/5 * * * *"),
        vigie_row("scout-scan:slack", "0 9 * * *"),
        backup,
    ]);
    w.fake
        .route("GET", "/v1/scouts", Answer::json(200, &vigie_scouts));
    w.fake
        .route("GET", "/v1/schedules", Answer::json(200, &vigie_crons));
    let (scouts, merged, todos) = snapshot_parts(&w).await;
    assert_eq!(scouts, vigie_scouts);
    assert_eq!(todos, json!(true));
    assert_eq!(
        names(&merged),
        [
            "notify-sync",
            "scout-scan:slack",
            "supervisor-pass",
            "vigie.backup"
        ],
        "each schedule once"
    );
    assert_eq!(schedule_of(&merged, "scout-scan:slack"), "0 9 * * *");
    assert_eq!(schedule_of(&merged, "notify-sync"), "*/5 * * * *");
    assert_eq!(schedule_of(&merged, "supervisor-pass"), "* * * * *");
    for (path, reads) in [("/v1/scouts", 1), ("/v1/schedules", 1)] {
        let sent = w.fake.requests_to("GET", path);
        assert_eq!(sent.len(), reads, "{path}");
        assert_eq!(
            sent[0].header("authorization"),
            Some(format!("Bearer {VIGIE_TOKEN}").as_str())
        );
        assert_eq!(sent[0].header("vigie-caller"), Some("service"));
        crate::tests::vigie_contract::assert_sent_fits("get", path, &sent[0].raw);
    }

    // Vigie not answering: no scout rows (null), and Overlord's own schedules alone.
    for path in ["/v1/scouts", "/v1/schedules"] {
        w.fake
            .route("GET", path, Answer::json(503, &json!({"error": "down"})));
    }
    let (scouts, alone, _) = snapshot_parts(&w).await;
    assert_eq!(scouts, Value::Null);
    assert_eq!(names(&alone), ["supervisor-pass"]);
}

// ── investigate (design spec §4.4) ──────────────────────────────────────────────────────────────────────────────────

/// What investigating the world's to-do asks of Vigie and answers: the to-do read, the ticket's slug, the to-do moved.
struct Investigation {
    id: String,
    slug: String,
    moved: Value,
}

impl Investigation {
    fn of(w: &World) -> Investigation {
        let mut moved = investigating_json(&w.id);
        moved["state"] = json!("in_progress");
        Investigation {
            id: w.id.clone(),
            slug: format!("investigate-{}", w.id),
            moved,
        }
    }

    fn path(&self) -> String {
        format!("/api/todos/{}/investigate?{P}", self.id)
    }

    fn read(&self, w: &World, answer: Answer) {
        w.fake
            .push("GET", &format!("/v1/todos/{}", self.id), answer);
    }

    fn move_to_in_progress(&self, w: &World, answer: Answer) {
        w.fake.push(
            "POST",
            &format!("/v1/todos/{}/investigate", self.id),
            answer,
        );
    }
}

#[tokio::test]
async fn investigate_opens_the_ticket_then_asks_vigie() {
    let w = world();
    let inv = Investigation::of(&w);
    inv.read(&w, Answer::json(200, &ticketed(&w.listed)));
    let vigie_answer = json!({"slug": inv.slug, "todo": ticketed(&inv.moved)});
    inv.move_to_in_progress(&w, Answer::json(200, &vigie_answer));
    let before = w.fake.requests().len();
    let answer = w.call(Method::POST, &inv.path(), &w.user(), None).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    // Vigie's answer, without the tickets it carries.
    assert_eq!(
        norm(&answer.json()),
        norm(&json!({"slug": inv.slug, "todo": inv.moved}))
    );
    let sent = w.fake.requests()[before..].to_vec();
    assert_eq!(sent.len(), 2, "{sent:#?}");
    assert_eq!(
        (sent[0].method.as_str(), sent[0].path.as_str()),
        ("GET", format!("/v1/todos/{}", inv.id).as_str())
    );
    assert_eq!(
        sorted(sent[0].query_pairs()),
        [("viewer".to_owned(), KEY.to_owned())]
    );
    assert_eq!(
        (sent[1].method.as_str(), sent[1].path.as_str()),
        ("POST", format!("/v1/todos/{}/investigate", inv.id).as_str())
    );
    assert_eq!(sent[1].json(), json!({"workspace": KEY, "slug": inv.slug}));
    assert_eq!(sent[1].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    crate::tests::vigie_contract::assert_sent_fits(&sent[1].method, &sent[1].path, &sent[1].raw);
    // The ticket is Overlord's, opened with today's title and status text.
    let ticket = crate::store::tickets::record_of(&w.f.open_db(), KEY, &inv.slug).unwrap();
    let text = w.listed["text"].as_str().unwrap();
    assert_eq!(ticket.title, text);
    assert_eq!(ticket.body, format!("investigate: {} — {text}", inv.id));
    // The audit row names the ticket, as it does against Overlord's own store.
    let (_, verb, _, outcome, detail) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str(), detail.as_deref()),
        ("todo.investigate", "ok", Some(inv.slug.as_str()))
    );
}

#[tokio::test]
async fn investigate_passes_vigie_s_refusal_of_the_read_through_and_opens_nothing() {
    let w = world();
    let inv = Investigation::of(&w);
    inv.read(&w, Answer::json(404, &json!({"error": "no todo in Vigie"})));
    let before = w.fake.requests().len();
    let answer = w.call(Method::POST, &inv.path(), &w.user(), None).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(answer.json(), json!({"error": "no todo in Vigie"}));
    assert_eq!(w.fake.requests().len(), before + 1);
    assert!(crate::store::tickets::record_of(&w.f.open_db(), KEY, &inv.slug).is_err());
    // A workspace Overlord does not hold is 404 before anything is asked.
    let nowhere = w
        .call(
            Method::POST,
            &format!("/api/todos/{}/investigate?project=%2Fnowhere", inv.id),
            &w.user(),
            None,
        )
        .await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);
    assert_eq!(w.fake.requests().len(), before + 1);
}

#[tokio::test]
async fn investigate_a_ticket_that_is_refused_leaves_the_todo_untouched() {
    let w = world();
    let inv = Investigation::of(&w);
    crate::store::tickets::add(
        &w.f.open_db(),
        KEY,
        &crate::store::tickets::NewTicket {
            slug: &inv.slug,
            title: "already there",
            ..crate::store::tickets::NewTicket::default()
        },
        T0,
    )
    .unwrap();
    inv.read(&w, Answer::json(200, &ticketed(&w.listed)));
    let before = w.fake.requests().len();
    let answer = w.call(Method::POST, &inv.path(), &w.user(), None).await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert!(answer.error().contains("already exists"), "{}", answer.text);
    // Vigie was read, not written: the to-do stays as it was.
    let sent = w.fake.requests()[before..].to_vec();
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert_eq!(sent[0].method, "GET");
}

#[tokio::test]
async fn investigate_step_three_failing_is_the_503_that_says_the_ticket_is_open() {
    let w = world();
    let inv = Investigation::of(&w);
    for (status, sent, why) in [
        (404, "no todo in Vigie", "no todo in Vigie"),
        (503, "the database is busy", "the database is busy"),
        (
            500,
            "the store is closed",
            "Vigie answered 500: the store is closed",
        ),
    ] {
        inv.read(&w, Answer::json(200, &ticketed(&w.listed)));
        inv.move_to_in_progress(&w, Answer::json(status, &json!({"error": sent})));
        let answer = w.call(Method::POST, &inv.path(), &w.user(), None).await;
        assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{status}");
        assert_eq!(
            answer.error(),
            format!(
                "ticket {} opened, todo not moved: {why}; set it in progress by hand",
                inv.slug
            ),
            "{status}"
        );
        // The ticket stays, as the message says; the next try meets it.
        assert!(crate::store::tickets::record_of(&w.f.open_db(), KEY, &inv.slug).is_ok());
        let (_, verb, _, outcome, _) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
        assert_eq!(
            (verb.as_str(), outcome.as_str()),
            ("todo.investigate", "refused")
        );
        crate::store::tickets::close(
            &w.f.open_db(),
            KEY,
            &inv.slug,
            "Lead",
            "closed by Lead",
            T0 + 1.0,
        )
        .unwrap();
        w.f.open_db()
            .conn()
            .execute("DELETE FROM subjects WHERE slug=?", [&inv.slug])
            .unwrap();
    }
}

#[tokio::test]
async fn investigate_while_vigie_is_off_is_refused_and_opens_no_ticket() {
    let w = world();
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let inv = Investigation::of(&w);
    let answer = w.call(Method::POST, &inv.path(), &w.user(), None).await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert!(
        answer.error().starts_with("to-dos are off"),
        "{}",
        answer.text
    );
    assert!(crate::store::tickets::record_of(&w.f.open_db(), KEY, &inv.slug).is_err());
    assert!(w.fake.requests().is_empty(), "{:#?}", w.fake.requests());
}

// ── hand-off: Overlord's own, over Vigie's reads and its state write ────────────────────────────────────────────────

fn handoff_path(id: &str) -> String {
    format!("/api/todos/{id}/hand-off?{P}")
}

/// Vigie's to-do `id`, not yet handed off.
fn hold(w: &World, id: &str) {
    let mut todo = w.todo.clone();
    todo["id"] = json!(id);
    w.fake.route(
        "GET",
        &format!("/v1/todos/{id}"),
        Answer::json(200, &ticketed(&todo)),
    );
}

/// Vigie takes the state write of to-do `id` and answers it in progress.
fn takes_the_state(w: &World, id: &str) {
    let mut todo = w.todo.clone();
    todo["id"] = json!(id);
    todo["state"] = json!("in_progress");
    w.fake.route(
        "POST",
        &format!("/v1/todos/{id}/state"),
        Answer::json(200, &ticketed(&todo)),
    );
}

#[tokio::test]
async fn the_panel_s_hand_off_tells_the_main_session_then_moves_the_todo_in_vigie() {
    let w = world();
    hold(&w, &w.id);
    takes_the_state(&w, &w.id);
    let answer = w
        .call(Method::POST, &handoff_path(&w.id), &w.user(), None)
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(answer.json(), json!({"state": "in_progress", "todo": w.id}));
    let told = w.told.sent.lock().unwrap().clone();
    let [(to, text)] = told.as_slice() else {
        panic!("one notice to the main session: {told:?}");
    };
    assert_eq!(to, "Lead");
    assert!(
        text.starts_with(&format!("[todo {}] Answer Ann\nfrom the user\n", w.id)),
        "{text}"
    );
    assert!(text.contains("Ann asks for the figures"), "{text}");
    // Vigie was read, then written as the user, in that order.
    let sent = w.fake.requests();
    assert_eq!(
        sent.iter()
            .map(|r| (r.method.as_str(), r.path.as_str()))
            .collect::<Vec<_>>(),
        [
            ("GET", format!("/v1/todos/{}", w.id).as_str()),
            ("POST", format!("/v1/todos/{}/state", w.id).as_str())
        ]
    );
    assert_eq!(sent[1].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    let written = sent[1].json();
    assert_eq!(written["state"], "in_progress");
    assert!(
        written["note"]
            .as_str()
            .unwrap()
            .starts_with("sent to the lead "),
        "{written}"
    );
    crate::tests::vigie_contract::assert_sent_fits(&sent[1].method, &sent[1].path, &sent[1].raw);
    let (_, verb, target, outcome, detail) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str(), detail.as_deref()),
        ("todo.hand-off", "ok", Some(w.id.as_str()))
    );
    assert_eq!(target.as_deref(), Some(format!("todo {}", w.id).as_str()));
}

#[tokio::test]
async fn the_panel_s_hand_off_is_refused_for_a_todo_already_handed_off_and_for_a_notice_the_main_session_refuses()
 {
    let w = world();
    // Already with the main session: 409, nobody told, Vigie read only.
    let mut handed = w.todo.clone();
    handed["state"] = json!("in_progress");
    handed["note"] = json!("sent to the lead 2027-01-14T10:00:00Z");
    w.fake.route(
        "GET",
        &format!("/v1/todos/{}", w.id),
        Answer::json(200, &ticketed(&handed)),
    );
    let again = w
        .call(Method::POST, &handoff_path(&w.id), &w.user(), None)
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.text);
    assert!(
        again.error().contains("is already with the main session"),
        "{}",
        again.text
    );
    assert_eq!(w.told.sent.lock().unwrap().len(), 0);
    assert_eq!(
        w.fake
            .requests_to("POST", &format!("/v1/todos/{}/state", w.id))
            .len(),
        0
    );
    // A notice she refuses: 409 in her words, the to-do untouched.
    hold(&w, &w.id);
    *w.told.refuse.lock().unwrap() = Some("Lead is mid-turn".to_owned());
    let refused = w
        .call(Method::POST, &handoff_path(&w.id), &w.user(), None)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(
        refused.error().contains("Lead is mid-turn"),
        "{}",
        refused.text
    );
    assert_eq!(
        w.fake
            .requests_to("POST", &format!("/v1/todos/{}/state", w.id))
            .len(),
        0
    );
    let (_, verb, _, outcome, _) = audit_rows(&w.f.open_db()).into_iter().next().unwrap();
    assert_eq!(
        (verb.as_str(), outcome.as_str()),
        ("todo.hand-off", "refused")
    );
    // A state write Vigie refuses after the notice: 409 saying the main session was told.
    *w.told.refuse.lock().unwrap() = None;
    w.fake.route(
        "POST",
        &format!("/v1/todos/{}/state", w.id),
        Answer::json(503, &json!({"error": "the database is busy"})),
    );
    let half = w
        .call(Method::POST, &handoff_path(&w.id), &w.user(), None)
        .await;
    assert_eq!(half.status, StatusCode::CONFLICT, "{}", half.text);
    assert!(
        half.error()
            .contains("the main session was told, but the state was not written"),
        "{}",
        half.text
    );
    assert_eq!(w.told.sent.lock().unwrap().len(), 1);
    // A to-do Vigie does not know passes Vigie's 404, an unknown workspace is overlordd's own.
    w.fake.route(
        "GET",
        "/v1/todos/nope",
        Answer::json(404, &json!({"error": "no todo nope"})),
    );
    let missing = w
        .call(Method::POST, &handoff_path("nope"), &w.user(), None)
        .await;
    assert_eq!(
        (missing.status, missing.error()),
        (StatusCode::NOT_FOUND, "no todo nope".to_owned())
    );
    let before = w.fake.requests().len();
    let nowhere = w
        .call(
            Method::POST,
            &format!("/api/todos/{}/hand-off?project=%2Fnowhere", w.id),
            &w.user(),
            None,
        )
        .await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test]
async fn a_bulk_hand_off_answers_each_id_and_a_refused_one_does_not_stop_the_others() {
    let w = world();
    let ids = ["a1", "gone", "c3"];
    for id in ["a1", "c3"] {
        hold(&w, id);
        takes_the_state(&w, id);
    }
    w.fake.route(
        "GET",
        "/v1/todos/gone",
        Answer::json(404, &json!({"error": "no todo gone"})),
    );
    let answer = w
        .call(
            Method::POST,
            &format!("/api/todos/bulk?{P}"),
            &w.user(),
            Some(&json!({"action": "hand-off", "ids": ids})),
        )
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let results = answer.json()["results"].as_array().unwrap().clone();
    assert_eq!(results.len(), 3);
    assert_eq!(
        results
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(results[0]["ok"], true);
    assert_eq!(results[0]["todo"]["id"], "a1");
    assert_eq!(
        (
            &results[1]["ok"],
            &results[1]["status"],
            &results[1]["error"]
        ),
        (&json!(false), &json!(404), &json!("no todo gone"))
    );
    assert_eq!(results[2]["ok"], true);
    assert_eq!(results[2]["todo"]["id"], "c3");
    assert!(
        !answer.text.contains("tickets"),
        "Vigie's tickets are not Overlord's contract"
    );
    // The two that were found were told, in ids order; the missing one was not.
    let told = w.told.sent.lock().unwrap().clone();
    assert_eq!(told.len(), 2);
    assert!(told[0].1.starts_with("[todo a1] "), "{}", told[0].1);
    assert!(told[1].1.starts_with("[todo c3] "), "{}", told[1].1);
    assert_eq!(w.fake.requests_to("POST", "/v1/todos/a1/state").len(), 1);
    assert_eq!(w.fake.requests_to("POST", "/v1/todos/c3/state").len(), 1);
    assert_eq!(w.fake.requests_to("POST", "/v1/todos/gone/state").len(), 0);
    assert_eq!(w.fake.requests_to("POST", "/v1/todos/bulk").len(), 0);
    // One audit row per id, as the id's own route writes one: its verb, `todo <id>`, and the outcome.
    let rows = audit_rows(&w.f.open_db());
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|r| r.1 == "todo.hand-off"), "{rows:?}");
    let mut outcomes: Vec<(String, String)> = rows
        .iter()
        .map(|r| (r.2.clone().unwrap(), r.3.clone()))
        .collect();
    outcomes.sort();
    assert_eq!(
        outcomes,
        [
            ("todo a1".to_owned(), "ok".to_owned()),
            ("todo c3".to_owned(), "ok".to_owned()),
            ("todo gone".to_owned(), "refused".to_owned()),
        ]
    );
}
