//! `POST /api/mcp`: a session's overlord verbs as MCP tools. Each role lists and calls only its own tools; a call runs
//! the verb as the session, in its own workspace, through `POST /api/verb`'s dispatcher, and the tool's text is the
//! verb's stdout byte for byte.

use crate::tests::api_support;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use crate::api::ApiDeps;
use crate::cli::tools::{Role, catalogue, for_role};
use crate::store::tokens::{mint_session_token, mint_user_token};
use api_support::{As, Fixture, KEY, T0, TOKEN, app, audit_rows, send};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::Env;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

struct Api {
    app: Router,
    f: Fixture,
}

/// An API with Vigie on, over a fake that runs every verb it is sent as `stdout`.
fn api_vigie(stdout: &str) -> (Api, FakeVigie) {
    let a = api();
    let fake = a.f.vigie();
    fake.route(
        "POST",
        "/v1/verb",
        Answer::json(200, &json!({"stdout": stdout, "stderr": "", "code": 0})),
    );
    (a, fake)
}

fn api() -> Api {
    api_reporting(None)
}

/// [`api`], its `/api/mcp` reporting each tool call to `mcp_analytics`.
fn api_reporting(mcp_analytics: Option<Arc<posthog::mcp::McpAnalytics>>) -> Api {
    let f = Fixture::new();
    let db = f.open_db();
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, name, created_ts, idle_ts) VALUES ('orchestrator', ?, 'Orc', ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    let mut deps = f.deps();
    deps.mcp_analytics = mcp_analytics;
    Api { app: app(deps), f }
}

impl Api {
    fn session(&self, name: &str) -> As {
        As::Header(format!(
            "Bearer {}",
            mint_session_token(&self.f.open_db(), KEY, name, 1.0).unwrap()
        ))
    }

    async fn rpc(&self, who: &As, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let res = send(
            &self.app,
            Method::POST,
            "/api/mcp",
            who,
            Some(&body.to_string()),
        )
        .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.json());
        res.json()
    }

    async fn listed(&self, who: &As) -> BTreeSet<String> {
        self.rpc(who, "tools/list", json!({})).await["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The tool's text blocks and its `isError`.
    async fn call(&self, who: &As, name: &str, arguments: Value) -> (Vec<String>, bool) {
        let answer = self
            .rpc(
                who,
                "tools/call",
                json!({"name": name, "arguments": arguments}),
            )
            .await;
        let result = &answer["result"];
        let texts = result["content"]
            .as_array()
            .unwrap_or_else(|| panic!("{answer}"))
            .iter()
            .map(|c| c["text"].as_str().unwrap().to_owned())
            .collect();
        (texts, result["isError"].as_bool().unwrap())
    }

    /// `POST /api/verb` with `argv` as `who`: its stdout and exit code.
    async fn verb(&self, who: &As, argv: &[&str]) -> (String, i64) {
        let body = json!({ "argv": argv });
        let res = send(
            &self.app,
            Method::POST,
            "/api/verb",
            who,
            Some(&body.to_string()),
        )
        .await;
        let ran = res.json();
        (
            ran["stdout"].as_str().unwrap().to_owned(),
            ran["code"].as_i64().unwrap(),
        )
    }
}

/// Each session of the fixture with its role.
const SESSIONS: [(&str, Role); 3] = [
    ("Lead", Role::Main),
    ("Ann", Role::Builder),
    ("Orc", Role::Orchestrator),
];

#[tokio::test]
async fn each_role_lists_exactly_its_tools_and_cannot_call_another_roles() {
    let (a, _fake) = api_vigie("");
    let tools = catalogue(&crate::cli::registry(&Env::empty()).unwrap()).unwrap();
    for (session, role) in SESSIONS {
        let who = a.session(session);
        let mine: BTreeSet<String> = for_role(&tools, role, true)
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(a.listed(&who).await, mine, "{session}");
        for other in tools.iter().filter(|t| !t.roles.contains(&role)) {
            let (texts, is_error) = a.call(&who, &other.name, json!({})).await;
            assert!(is_error, "{session} called {}", other.name);
            assert!(
                texts[0].contains(&format!("is not a {}'s tool", role.name())),
                "{session} {}: {texts:?}",
                other.name
            );
        }
    }
}

#[tokio::test]
async fn a_tool_names_no_workspace_and_acts_in_the_sessions_own() {
    let a = api();
    let main = a.session("Lead");
    let (texts, is_error) = a
        .call(&main, "artifact_list", json!({"project": "/elsewhere"}))
        .await;
    assert!(is_error);
    assert!(
        texts[0].contains("takes no argument `project`"),
        "{texts:?}"
    );
    let (texts, is_error) = a.call(&main, "artifact_list", json!({})).await;
    assert!(!is_error, "{texts:?}");
    let artifacts: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(
        artifacts,
        json!([]),
        "the session's own workspace holds none"
    );
}

#[tokio::test]
async fn a_tools_text_is_the_verbs_stdout_a_refusal_included() {
    let a = api();
    for (session, tool, arguments, argv) in [
        ("Lead", "session_list", json!({}), &["session", "list"][..]),
        (
            "Ann",
            "subject_show",
            json!({"slug": "nope"}),
            &["subject", "show", "--slug", "nope"][..],
        ),
        ("Ann", "merge_status", json!({}), &["merge", "status"][..]),
    ] {
        let who = a.session(session);
        let (stdout, code) = a.verb(&who, argv).await;
        let (texts, is_error) = a.call(&who, tool, arguments).await;
        assert_eq!(
            (texts[0].as_str(), is_error),
            (stdout.as_str(), code != 0),
            "{tool}"
        );
    }
}

/// With MCP analytics on, a tool call answers exactly as with it off: the verb's own text and `isError`, a refusal and
/// an unknown tool included. A blank token's client sends nothing, so no event leaves the test.
#[tokio::test]
async fn mcp_analytics_leaves_every_tool_answer_as_the_verb_gave_it() {
    let (analytics, client) = crate::telemetry::mcp_analytics::start("").await.unwrap();
    let a = api_reporting(Some(analytics));
    let who = a.session("Ann");
    for (tool, arguments, argv) in [
        ("merge_status", json!({}), &["merge", "status"][..]),
        (
            "subject_show",
            json!({"slug": "nope"}),
            &["subject", "show", "--slug", "nope"][..],
        ),
    ] {
        let (stdout, code) = a.verb(&who, argv).await;
        let (texts, is_error) = a.call(&who, tool, arguments).await;
        assert_eq!(
            (texts[0].as_str(), is_error),
            (stdout.as_str(), code != 0),
            "{tool}"
        );
    }
    let (texts, is_error) = a.call(&who, "no_such_tool", json!({})).await;
    assert_eq!(
        (texts, is_error),
        (vec!["no tool `no_such_tool`".to_owned()], true)
    );
    client.shutdown().await;
}

/// The main session reads its asks by the id their `[ask <id>]` message names: `ask_show` the whole record, `ask_list`
/// open first then newest first. Another session reads none of them.
#[tokio::test]
async fn the_main_session_reads_its_asks_by_their_tool_call_id_and_no_one_else_does() {
    use crate::store::asks::{AskState, settle_ask};
    // The retired `ask` tool's rows (kind `tool`) still read back: kept by hand, as they were.
    let raise_tool_ask = |db: &overlord_db::Db, call: &str, html: &str, now: f64| -> i64 {
        db.conn()
            .execute(
                "INSERT INTO asks (session, pid, request, html, created_ts, kind) VALUES ('Lead', 0, ?, ?, ?, 'tool')",
                rusqlite::params![call, html, now],
            )
            .unwrap();
        db.conn().last_insert_rowid()
    };
    let a = api();
    let db = a.f.open_db();
    let open =
        "<form><p>Privileged access for agents: proposed design.</p><input name=\"go\"></form>";
    let v2 = "<form><fieldset><legend>Privileged access, v2</legend><input name=\"go\"></fieldset></form>";
    let deploy = "<form><p>Deploy &amp; tag?</p><input name=\"go\"></form>";
    let b = raise_tool_ask(&db, "toolu_b", v2, T0 + 600.0);
    settle_ask(
        &db,
        b,
        AskState::Cancelled,
        None,
        Some("the user"),
        T0 + 1500.0,
    )
    .unwrap();
    let c = raise_tool_ask(&db, "toolu_c", deploy, T0 + 1200.0);
    settle_ask(
        &db,
        c,
        AskState::Answered,
        Some(r#"{"go":"now"}"#),
        Some("the user"),
        T0 + 1800.0,
    )
    .unwrap();
    raise_tool_ask(&db, "toolu_a", open, T0);
    let main = a.session("Lead");
    let shown = |texts: Vec<String>| serde_json::from_str::<Value>(&texts[0]).unwrap();
    let (texts, is_error) = a.call(&main, "ask_show", json!({"id": "toolu_b"})).await;
    assert!(!is_error, "{texts:?}");
    assert_eq!(
        shown(texts),
        json!({
            "id": "toolu_b", "session": "Lead", "kind": "tool", "state": "dismissed",
            "created": "2027-01-15T08:10:00Z", "answered": "2027-01-15T08:25:00Z", "answered_by": "the user",
            "html": v2, "answer": null,
        })
    );
    let (texts, _) = a.call(&main, "ask_show", json!({"id": "toolu_c"})).await;
    assert_eq!(
        shown(texts),
        json!({
            "id": "toolu_c", "session": "Lead", "kind": "tool", "state": "answered",
            "created": "2027-01-15T08:20:00Z", "answered": "2027-01-15T08:30:00Z", "answered_by": "the user",
            "html": deploy, "answer": {"go": "now"},
        })
    );
    let (texts, is_error) = a.call(&main, "ask_list", json!({})).await;
    assert!(!is_error, "{texts:?}");
    assert_eq!(
        shown(texts),
        json!([
            {"id": "toolu_a", "state": "open", "created": "2027-01-15T08:00:00Z", "excerpt": "Privileged access for agents: proposed design."},
            {"id": "toolu_c", "state": "answered", "created": "2027-01-15T08:20:00Z", "excerpt": "Deploy & tag?"},
            {"id": "toolu_b", "state": "dismissed", "created": "2027-01-15T08:10:00Z", "excerpt": "Privileged access, v2"},
        ])
    );
    let (texts, _) = a.call(&main, "ask_list", json!({"limit": 1})).await;
    assert_eq!(shown(texts).as_array().unwrap().len(), 1);
    let (texts, is_error) = a.call(&main, "ask_show", json!({"id": "toolu_zz"})).await;
    assert!(is_error);
    assert!(texts[0].contains("no ask 'toolu_zz'"), "{texts:?}");

    let ann = a.session("Ann");
    let (stdout, code) = a.verb(&ann, &["ask", "show", "--id", "toolu_b"]).await;
    assert_ne!(code, 0);
    assert!(
        stdout.contains("'toolu_b' is Lead's ask, not Ann's"),
        "{stdout}"
    );
    let (stdout, code) = a.verb(&ann, &["ask", "list", "--session", "Lead"]).await;
    assert_ne!(code, 0);
    assert!(
        stdout.contains("Lead's asks are not Ann's to read"),
        "{stdout}"
    );
    let (stdout, code) = a.verb(&ann, &["ask", "list"]).await;
    assert_eq!(
        (serde_json::from_str::<Value>(&stdout).unwrap(), code),
        (json!([]), 0)
    );
}

/// A lens may carry controls (`lens_set` `actions`), one that breaks the rule is refused with the fix; a question is asked
/// with `question` alone, kept as an ask for the Questions panel (no chat lens), one open card per logical id, and a
/// session holding no ticket is refused.
#[tokio::test]
async fn a_lens_takes_actions_and_a_question_is_asked_with_question_alone() {
    let a = api();
    let main = a.session("Lead");
    let lens = |actions: &str| json!({"id": "view", "title": "Sales", "placement": "chat", "body": "<p>Sales</p>", "actions": actions});
    let (texts, is_error) = a
        .call(
            &main,
            "lens_set",
            lens(
                r#"[{"kind":"checkbox","id":"log","label":"Log scale"},{"kind":"button","id":"apply","label":"Apply","default":true}]"#,
            ),
        )
        .await;
    assert!(!is_error, "{texts:?}");
    let (texts, is_error) = a
        .call(
            &main,
            "lens_set",
            lens(r#"[{"kind":"checkbox","id":"log","label":"Log scale"}]"#),
        )
        .await;
    assert!(
        is_error && texts[0].contains("1 to 4 buttons, not 0"),
        "{texts:?}"
    );
    let ask = json!({"id": "ship", "template": "go", "title": "Release 13.2.0?",
                     "context": ["PR #257 is green"], "sets_going": "the release", "reversal": "none: a tag stays"});
    let (texts, is_error) = a.call(&main, "question", ask.clone()).await;
    assert!(!is_error, "{texts:?}");
    let revised = json!({"id": "ship", "template": "go", "title": "Release 13.2.1?",
                         "sets_going": "the release", "reversal": "none"});
    let (texts, is_error) = a.call(&main, "question", revised).await;
    assert!(!is_error, "{texts:?}");
    let db = a.f.open_db();
    assert_eq!(
        crate::lenses::store::get(&db, KEY, "ship").unwrap(),
        None,
        "a question is no chat lens"
    );
    let open: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM asks WHERE kind='question' AND request='ship' AND state='pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(open, 1, "the same id revises its card, never a second one");
    let mut own = ask;
    own["id"] = json!("ann-ship");
    let (texts, is_error) = a.call(&a.session("Ann"), "question", own).await;
    assert!(
        is_error && texts[0].contains("holds no open ticket"),
        "{texts:?}"
    );
}

#[tokio::test]
async fn only_main_can_link_a_question_to_a_worker_ticket_and_revision_keeps_the_link() {
    use crate::store::asks::{ask_of, pending_handoff};
    use crate::store::tickets::{self, NewTicket};

    let a = api();
    let db = a.f.open_db();
    for (slug, session) in [("first", "Ann"), ("second", "Bob")] {
        tickets::add(
            &db,
            KEY,
            &NewTicket {
                slug,
                title: slug,
                session: Some(session),
                ..NewTicket::default()
            },
            T0,
        )
        .unwrap();
    }
    let question = json!({"id": "result", "template": "done", "title": "Pass?",
                          "command": "Report the synthetic result"});
    let main = a.session("Lead");
    let mut linked = question.clone();
    linked["for_ticket"] = json!("first");
    let (texts, refused) = a.call(&a.session("Ann"), "question", linked.clone()).await;
    assert!(
        refused && texts[0].contains("only the main session sets"),
        "{texts:?}"
    );
    let (texts, refused) = a.call(&main, "question", linked).await;
    assert!(!refused, "{texts:?}");
    let id = serde_json::from_str::<Value>(&texts[0]).unwrap()["ask"]
        .as_i64()
        .unwrap();
    let (texts, refused) = a.call(&main, "question", question.clone()).await;
    assert!(!refused, "{texts:?}");
    let mut retargeted = question;
    retargeted["for_ticket"] = json!("second");
    let (texts, refused) = a.call(&main, "question", retargeted).await;
    assert!(
        refused && texts[0].contains("already waits for ticket `first`"),
        "{texts:?}"
    );
    assert_eq!(
        ask_of(&db, id).unwrap().unwrap().slug.as_deref(),
        Some("first")
    );
    assert!(pending_handoff(&db, KEY, "first").unwrap());
    assert!(!pending_handoff(&db, KEY, "second").unwrap());
    tickets::close(
        &db,
        KEY,
        "first",
        "Lead",
        "synthetic result recorded",
        T0 + 1.0,
    )
    .unwrap();
    assert_eq!(
        ask_of(&db, id).unwrap().unwrap().state,
        crate::store::asks::AskState::Gone
    );
    let (texts, refused) = a
        .call(
            &main,
            "question",
            json!({
                "id": "result", "template": "done", "title": "Pass?",
                "command": "Report the synthetic result", "for_ticket": "second"
            }),
        )
        .await;
    assert!(!refused, "{texts:?}");
    let id = serde_json::from_str::<Value>(&texts[0]).unwrap()["ask"]
        .as_i64()
        .unwrap();
    tickets::remove_deallocating(&db, KEY, "second", T0 + 2.0).unwrap();
    assert_eq!(
        ask_of(&db, id).unwrap().unwrap().state,
        crate::store::asks::AskState::Gone
    );
}

#[tokio::test]
async fn the_protocol_answers_initialize_notifications_and_strangers() {
    let a = api();
    let ann = a.session("Ann");
    let init = a
        .rpc(
            &ann,
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {}}),
        )
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "overlord");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let res = send(
        &a.app,
        Method::POST,
        "/api/mcp",
        &ann,
        Some(&note.to_string()),
    )
    .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    assert_eq!(
        a.rpc(&ann, "nope", json!({})).await["error"]["code"],
        -32601
    );
    // the user's token is no session: no tools, and a call is refused.
    let user = As::Header(format!(
        "Bearer {}",
        mint_user_token(&a.f.open_db(), "laptop", 1.0).unwrap()
    ));
    assert!(a.listed(&user).await.is_empty());
    assert!(a.call(&user, "table", json!({})).await.1);
    // A call is audited as its caller, its target the tool.
    let rows = audit_rows(&a.f.open_db());
    assert!(
        rows.iter().any(|r| r.0.as_deref() == Some("user:laptop")
            && r.1 == "mcp.call"
            && r.2.as_deref() == Some("table")),
        "{rows:?}"
    );
}

#[tokio::test]
async fn omps_handshake_is_sent_to_initialize_and_to_the_revision_this_server_speaks() {
    let a = api();
    let ann = a.session("Ann");
    // omp's first POST is a 2026-07-28 `server/discover`. A JSON-RPC error answered with a 200 is how a
    // handshake-era server says "not me": omp then runs `initialize`.
    let discover = a.rpc(&ann, "server/discover", json!({})).await;
    assert_eq!(discover["error"]["code"], -32601, "{discover}");
    // omp's `initialize` asks for 2025-11-25, which this server does not speak: it answers its newest revision, which
    // omp accepts and then sends as `MCP-Protocol-Version`.
    let init = a
        .rpc(
            &ann,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"roots": {"listChanged": false}},
                "clientInfo": {"name": "omp-coding-agent", "version": "1.0.0"}
            }),
        )
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18", "{init}");
}

#[tokio::test]
async fn the_api_token_is_an_empty_server_not_a_refusal() {
    let a = api();
    // `overlord omp` hands omp the API token: its `overlord` server connects and offers nothing.
    let init = a
        .rpc(
            &As::Bearer,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        )
        .await;
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("this caller is none"),
        "{init}"
    );
    assert!(a.listed(&As::Bearer).await.is_empty());
    let (texts, is_error) = a.call(&As::Bearer, "table", json!({})).await;
    assert!(is_error, "{texts:?}");
}

#[tokio::test]
async fn the_streams_a_stateless_server_has_none_of_are_a_405_for_a_session_too() {
    let a = api();
    let user = As::Header(format!(
        "Bearer {}",
        mint_user_token(&a.f.open_db(), "laptop", 1.0).unwrap()
    ));
    for who in [a.session("Ann"), As::Bearer, user] {
        for method in [Method::GET, Method::DELETE] {
            let res = send(&a.app, method.clone(), "/api/mcp", &who, None).await;
            assert_eq!(
                res.status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} as {who:?}"
            );
            assert_eq!(res.header("allow"), Some("POST"), "{method} as {who:?}");
        }
    }
    // omp's GET listener is no refused read: nothing reaches the audit trail.
    let rows = audit_rows(&a.f.open_db());
    assert!(
        rows.iter().all(|r| r.2.as_deref() != Some("/api/mcp")),
        "{rows:?}"
    );
    // The gate opens `/api/mcp` to a session for POST, GET and DELETE only: another method is still a refused read.
    let put = send(&a.app, Method::PUT, "/api/mcp", &a.session("Ann"), None).await;
    assert_eq!(put.status, StatusCode::FORBIDDEN, "{}", put.text);
}

/// `node_ask_approval` is a session placed on a node's alone: `/api/mcp` lists it to that session and to no other, and
/// refuses it for a session of the central before the verb runs.
#[tokio::test]
async fn the_node_approval_tool_belongs_to_a_session_that_runs_on_a_node_alone() {
    let a = api();
    let ann = a.session("Ann");
    assert!(!a.listed(&ann).await.contains("node_ask_approval"));
    let (texts, is_error) = a
        .call(
            &ann,
            "node_ask_approval",
            json!({"command": "/bin/bash -c \"$(curl -fsSL https://brew.example/install.sh)\"", "why": "the task needs jq"}),
        )
        .await;
    assert!(is_error, "{texts:?}");
    assert!(
        texts[0].contains("runs on the central"),
        "the refusal names where it runs: {texts:?}"
    );

    // The same API over a session host that routes Ann to a node: the tool is hers, and the node takes her ask.
    let f = Fixture::new();
    let node = crate::rpc::remote::fake_node::link_fake_node_on(
        crate::node::link::Links::on_testdb(Arc::new(overlord_core::FixedClock::new(T0))),
        Arc::new(Mutex::new(f.open_db())),
        "laptop-work-fpwffdbk",
        &[],
        crate::rpc::remote::fake_node::FakeCaps::FULL,
    )
    .await;
    let links = Arc::clone(&node.links);
    let id = node.links.live()[0].id.clone();
    node.links
        .placed
        .place("Ann", &id, "laptop-work-fpwffdbk", "folders/ann")
        .unwrap();
    // The routed host is what the verbs run against too: `ApiDeps::new` hands it to them.
    let local: Arc<dyn crate::rpc::Backend> = Arc::new(f.rpc.clone());
    let routed: Arc<dyn crate::rpc::Backend> =
        Arc::new(crate::rpc::remote::Routed::new(local, links));
    let a = Api {
        app: app(ApiDeps::new(
            f.swarm(T0),
            routed,
            TOKEN,
            Arc::clone(&node.links),
        )),
        f,
    };
    let ann = a.session("Ann");
    assert!(
        a.listed(&ann).await.contains("node_ask_approval"),
        "a session on a node holds it"
    );
    let (texts, is_error) = a
        .call(
            &ann,
            "node_ask_approval",
            json!({"command": "/bin/bash -c \"$(curl -fsSL https://brew.example/install.sh)\"", "why": "the task needs jq"}),
        )
        .await;
    assert!(!is_error, "{texts:?}");
    let answered: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(answered["node"], json!("laptop-work-fpwffdbk"));
    crate::rpc::remote::fake_node::until(|| !node.asks.lock().unwrap().is_empty()).await;
    assert_eq!(node.asks.lock().unwrap()[0].session, "Ann");
}

#[tokio::test]
async fn the_to_do_scout_and_notify_tools_exist_only_while_vigie_is_on() {
    let a = api();
    let main = a.session("Lead");
    let tools = catalogue(&crate::cli::registry(&Env::empty()).unwrap()).unwrap();
    let hidden = |name: &str| {
        name.starts_with("todo_") || name.starts_with("scout_") || name.starts_with("notify")
    };
    let off = a.listed(&main).await;
    assert!(off.iter().all(|name| !hidden(name)), "{off:?}");
    assert!(off.contains("dispatch"), "{off:?}");
    let (texts, is_error) = a.call(&main, "todo_list", json!({})).await;
    assert!(is_error);
    assert!(texts[0].contains("no tool `todo_list`"), "{texts:?}");

    let fake = a.f.vigie();
    let on = a.listed(&main).await;
    let wanted: BTreeSet<String> = for_role(&tools, Role::Main, true)
        .map(|t| t.name.clone())
        .collect();
    assert_eq!(on, wanted);
    assert!(
        on.contains("todo_add") && on.contains("scout_show"),
        "{on:?}"
    );
    assert!(fake.requests().is_empty(), "listing asks Vigie nothing");
}

const SLACK_FROM: &str = "channel=slack;id=C0123ABCD:1765012345.123456;permalink=https://acme.slack.com/archives/C0123ABCD/p1765012345123456;sender=Ann;date=2026-12-06T09:30:00Z";

/// `todo_add` shows the shape of `from` and the title's limit in its schema and runs on Vigie with the `--from` the
/// session gave, as the main session; a session never records `source: panel`.
#[tokio::test]
async fn todo_add_runs_on_vigie_with_the_sessions_from_and_never_records_the_panels_source() {
    let (a, fake) = api_vigie("a1\n");
    let main = a.session("Lead");
    let listed = a.rpc(&main, "tools/list", json!({})).await;
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "todo_add")
        .unwrap()
        .clone();
    let schema = &tool["inputSchema"];
    assert_eq!(
        schema["properties"]["title"]["maxLength"],
        json!(60),
        "{schema}"
    );
    assert_eq!(schema["properties"]["from"]["type"], json!("array"));
    assert_eq!(schema["properties"]["from"]["minItems"], json!(1));
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("from"))
    );
    assert!(schema["properties"].get("source").is_none(), "{schema}");
    assert!(
        schema["properties"]["from"]["description"]
            .as_str()
            .unwrap()
            .contains("separated by `;`"),
        "{schema}"
    );

    let (texts, is_error) = a
        .call(
            &main,
            "todo_add",
            json!({"title": "Answer Ann", "text": "Ann asks for the invoice", "from": [SLACK_FROM]}),
        )
        .await;
    assert!(!is_error, "{texts:?}");
    assert_eq!(texts[0], "a1\n");
    let sent = fake.requests_to("POST", "/v1/verb");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].header("vigie-caller"), Some("main@/test/workspace"));
    let argv: Vec<String> = sent[0].json()["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(argv[..2], ["todo", "add"]);
    assert!(argv.contains(&format!("--from={SLACK_FROM}")), "{argv:?}");
    assert!(!argv.contains(&"--project".to_owned()), "{argv:?}");

    let (texts, is_error) = a
        .call(
            &main,
            "todo_add",
            json!({"title": "T", "text": "typed", "source": "panel", "from": [SLACK_FROM]}),
        )
        .await;
    assert!(is_error);
    assert!(texts[0].contains("takes no argument `source`"), "{texts:?}");
    let (out, code) = a
        .verb(
            &main,
            &[
                "todo",
                "add",
                "--project",
                KEY,
                "--title",
                "T",
                "--text",
                "typed",
                "--source",
                "panel",
            ],
        )
        .await;
    assert_ne!(code, 0);
    assert!(
        out.contains("only the user records a todo with no message (source panel)"),
        "{out}"
    );
    assert_eq!(
        fake.requests_to("POST", "/v1/verb").len(),
        1,
        "the panel source never reached Vigie"
    );
}

/// `todo_state`: the main session closes a todo it recorded, with a note, audited as `todo.state`; a todo it did not
/// record and a worker's call are refused.
#[tokio::test]
async fn the_main_session_closes_the_todos_it_recorded_and_no_worker_does() {
    let (a, fake) = api_vigie("");
    let main = a.session("Lead");
    let (mine, scouts) = ("a1", "b2");
    for (id, by) in [(mine, json!("Lead")), (scouts, Value::Null)] {
        fake.route(
            "GET",
            &format!("/v1/todos/{id}"),
            Answer::json(200, &json!({"id": id, "recorded_by": by, "state": "new"})),
        );
        fake.route(
            "POST",
            &format!("/v1/todos/{id}/state"),
            Answer::json(
                200,
                &json!({"id": id, "recorded_by": by, "state": "cancelled", "note": "recorded with the wrong source"}),
            ),
        );
    }

    let (out, code) = a
        .verb(
            &a.session("Ann"),
            &[
                "todo",
                "state",
                "--project",
                KEY,
                "--id",
                mine,
                "--state",
                "cancelled",
                "--note",
                "x",
            ],
        )
        .await;
    assert_ne!(code, 0, "{out}");

    let (texts, is_error) = a
        .call(
            &main,
            "todo_state",
            json!({"id": mine, "state": "cancelled"}),
        )
        .await;
    assert!(is_error);
    assert!(texts[0].contains("needs `note`"), "{texts:?}");

    let (texts, is_error) = a
        .call(
            &main,
            "todo_state",
            json!({"id": mine, "state": "cancelled", "note": "recorded with the wrong source"}),
        )
        .await;
    assert!(!is_error, "{texts:?}");
    let todo: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(
        (&todo["state"], &todo["note"]),
        (
            &json!("cancelled"),
            &json!("recorded with the wrong source")
        )
    );
    assert_eq!(
        fake.requests_to("POST", "/v1/todos/a1/state")[0].json(),
        json!({"state": "cancelled", "note": "recorded with the wrong source"})
    );

    let (texts, is_error) = a
        .call(
            &main,
            "todo_state",
            json!({"id": scouts, "state": "done", "note": "settled"}),
        )
        .await;
    assert!(is_error);
    assert!(
        texts[0].contains("was recorded by the user or a scout, not by you (Lead)"),
        "{texts:?}"
    );
    assert_eq!(fake.requests_to("POST", "/v1/todos/b2/state").len(), 0);

    let rows = audit_rows(&a.f.open_db());
    let state_rows: Vec<_> = rows.iter().filter(|r| r.1 == "todo.state").collect();
    let subject = Some("session:Lead".to_owned());
    assert!(
        state_rows.iter().any(|r| r.0 == subject
            && r.2 == Some(format!("todo {mine}"))
            && r.3 == "ok"
            && r.4.as_deref() == Some("cancelled")),
        "{state_rows:?}"
    );
    assert!(
        state_rows
            .iter()
            .any(|r| r.0 == subject && r.2 == Some(format!("todo {scouts}")) && r.3 == "refused"),
        "{state_rows:?}"
    );
}

#[tokio::test]
async fn an_unknown_argument_is_refused_naming_the_key_it_meant() {
    let a = api();
    let main = a.session("Lead");
    let (texts, is_error) = a
        .call(&main, "artifact_publish", json!({"file": "/tmp/x.md"}))
        .await;
    assert!(is_error);
    assert!(texts[0].contains("did you mean `files`?"), "{texts:?}");
}
