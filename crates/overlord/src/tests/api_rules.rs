//! The session rules as API routes (Settings → Prompts → Rules): listed rendered, amended, added and cleared from the
//! user's session, each write rewriting every brief as `rule set|clear` does.

use crate::tests::api_support;

use api_support::{As, Fixture, KEY, T0, app, audit_rows, running, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

struct Api {
    f: Fixture,
    app: Router,
    session: As,
}

/// The fixture's workspace, Ann (pane p1) holding a ticket and Bob (p2) holding none, both running the agent.
fn api() -> Api {
    let f = Fixture::new();
    for (pane, name) in [("p1", "Ann"), ("p2", "Bob")] {
        f.rpc
            .0
            .lock()
            .unwrap()
            .children
            .insert(pane.to_owned(), Some(running(name)));
    }
    f.open_db()
        .conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES (?, 't-ann', 'A', 'Ann', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let session = As::Session(sign_in(&f.open_db(), T0));
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    Api {
        app: app(deps),
        f,
        session,
    }
}

impl Api {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> api_support::Answer {
        let sep = if path.contains('?') { '&' } else { '?' };
        let url = format!("/api{path}{sep}project={}", KEY.replace('/', "%2F"));
        let text = body.map(|b| b.to_string());
        send(&self.app, method, &url, &self.session, text.as_deref()).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let res = self.call(method, path, body).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.json()
    }

    async fn rule(&self, id: &str) -> Value {
        self.ok(Method::GET, &format!("/rules/{id}"), None).await
    }

    /// Who the session host was told something: the `prompt` calls' sessions.
    fn told(&self) -> Vec<String> {
        self.f
            .rpc
            .calls()
            .into_iter()
            .filter(|c| c[0] == "prompt")
            .map(|c| c[1].as_str().unwrap().to_owned())
            .collect()
    }

    /// Ann's brief file as the last rewrite left it.
    fn ann_brief(&self) -> String {
        let path: String = self
            .f
            .open_db()
            .conn()
            .query_row(
                "SELECT brief FROM sessions WHERE workspace=? AND name='Ann'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        std::fs::read_to_string(path).unwrap()
    }
}

/// The shipped brief's rule ids, in its order.
fn template_ids() -> Vec<String> {
    overlord_core::prompt_doc::PromptDoc::parse(crate::swarm::brief::BRIEF_TEMPLATE)
        .unwrap()
        .rules
        .into_iter()
        .map(|r| r.id)
        .collect()
}

#[tokio::test]
async fn the_list_holds_every_repo_rule_rendered_as_a_session_reads_it_with_its_template() {
    let a = api();
    let list = a.ok(Method::GET, "/rules", None).await;
    assert_eq!(list["version"], json!(1));
    let rules = list["rules"].as_array().unwrap();
    let ids: Vec<String> = rules
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, template_ids(), "in the brief's order");
    assert!(rules.iter().all(|r| r["prompt"] == "worker"));
    let peers = rules.iter().find(|r| r["id"] == "peers").unwrap();
    assert_eq!(peers["added"], json!(false));
    assert_eq!(peers["amended"], json!(false));
    assert_eq!(peers["base_moved"], json!(false));
    assert_eq!(peers["file"], json!("worker.toml"));
    let template = peers["template"].as_str().unwrap();
    assert!(template.contains("{{ PEERS_START }}"), "{template}");
    assert_eq!(peers["repo"], peers["template"]);
    let text = peers["text"].as_str().unwrap();
    assert!(
        text.contains("You are Agent") && !text.contains("{{"),
        "{text}"
    );
    assert_eq!(a.rule("peers").await, *peers);
}

#[tokio::test]
async fn an_amendment_rewrites_every_brief_tells_the_ticket_holder_and_its_reset_gives_the_repo_text_back()
 {
    let a = api();
    let repo = a.rule("merge").await["template"].clone();
    let set = a
        .ok(
            Method::PUT,
            "/rules/merge",
            Some(json!({ "text": "Only {{ MAIN }} merges." })),
        )
        .await;
    assert_eq!(set["rule"]["amended"], json!(true));
    assert_eq!(set["rule"]["template"], json!("Only {{ MAIN }} merges."));
    assert_eq!(set["rule"]["text"], json!("Only Lead merges."));
    assert_eq!(set["rule"]["repo"], repo);
    assert_eq!(
        set["briefs"],
        json!({ "changed": true, "rebriefed": ["Ann"], "pending": ["Bob"], "pane_gone": [], "version": 2 })
    );
    assert_eq!(a.told(), ["Ann"]);
    assert!(a.ann_brief().contains("Only Lead merges."));
    let (subject, verb, target, outcome, detail) = audit_rows(&a.f.open_db()).remove(0);
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str()
        ),
        (Some("web:user"), "rule.set", Some("merge"), "ok")
    );
    assert_eq!(detail.as_deref(), Some("23 bytes"));

    let cleared = a.ok(Method::DELETE, "/rules/merge", None).await;
    assert_eq!(cleared["cleared"], json!(true));
    assert_eq!(cleared["briefs"]["changed"], json!(true));
    assert_eq!(cleared["briefs"]["version"], json!(3));
    let back = a.rule("merge").await;
    assert_eq!(back["amended"], json!(false));
    assert_eq!(back["template"], repo);
    assert!(!a.ann_brief().contains("Only Lead merges."));
}

#[tokio::test]
async fn an_added_rule_lists_without_a_repo_text_and_its_clear_removes_it() {
    let a = api();
    let set = a
        .ok(
            Method::PUT,
            "/rules/house.style",
            Some(json!({ "text": "Write short.", "new": true })),
        )
        .await;
    assert_eq!(set["rule"]["added"], json!(true));
    assert_eq!(set["rule"]["repo"], Value::Null);
    assert_eq!(set["rule"]["file"], json!("worker.toml"));
    assert!(a.ann_brief().contains("<rule id=\"house.style\">"));
    let list = a.ok(Method::GET, "/rules", None).await;
    let ids: Vec<String> = list["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect();
    let mut read = template_ids();
    read.push("house.style".to_owned());
    assert_eq!(
        ids, read,
        "an added rule reads after the repo's, before the footer"
    );

    assert_eq!(
        a.ok(Method::DELETE, "/rules/house.style", None).await["cleared"],
        json!(true)
    );
    let gone = a.call(Method::GET, "/rules/house.style", None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND, "{}", gone.text);
    assert!(!a.ann_brief().contains("house.style"));
    let again = a.ok(Method::DELETE, "/rules/house.style", None).await;
    assert_eq!(again["cleared"], json!(false));
    assert_eq!(again["briefs"]["changed"], json!(false));
}

#[tokio::test]
async fn a_write_the_rule_store_refuses_is_409_in_its_words_and_rewrites_no_brief() {
    let a = api();
    for (id, body, said) in [
        (
            "nope",
            json!({ "text": "x" }),
            "`nope` is no repo rule; pass --new",
        ),
        (
            "merge",
            json!({ "text": "x", "new": true }),
            "`merge` is a repo rule",
        ),
        (
            "merge",
            json!({ "text": "<rule id=\"x\">\nx" }),
            "carries no <rule> or <example> tags",
        ),
        ("merge", json!({ "text": "{{ NOPE }}" }), "NOPE"),
    ] {
        let res = a
            .call(Method::PUT, &format!("/rules/{id}"), Some(body))
            .await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{id}: {}", res.text);
        assert!(res.error().contains(said), "{id}: {}", res.error());
    }
    assert_eq!(a.ok(Method::GET, "/rules", None).await["version"], json!(1));
    assert_eq!(a.told(), Vec::<String>::new());
}
