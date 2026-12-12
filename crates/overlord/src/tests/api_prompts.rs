//! The Prompts API (Settings → Roles): the roles and their stacks, the parts and their rules read as a session reads
//! them, each write held to its preview's confirm and followed by the one rebrief it owes, the preview's blast radius,
//! fork, promote, history, and a role's assembly. Every answer is held to the `OpenAPI` document by `api_support::send`.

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

/// The fixture's workspace, Ann (pane p1) holding a ticket and Bob (p2) holding none, both workers running the agent.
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
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
        res.json()
    }

    async fn get(&self, path: &str) -> Value {
        self.ok(Method::GET, path, None).await
    }

    /// The confirm a write to part `id` restates: what its preview of `change` shows.
    async fn confirm(&self, id: &str, change: Value) -> Value {
        self.ok(
            Method::POST,
            &format!("/parts/{id}/preview"),
            Some(json!({ "change": change })),
        )
        .await["confirm"]
            .clone()
    }

    async fn rule(&self, part: &str, id: &str) -> Value {
        self.get(&format!("/parts/{part}/rules/{id}")).await
    }

    async fn assembly(&self, role: &str) -> String {
        self.get(&format!("/roles/{role}/assembly")).await["text"]
            .as_str()
            .unwrap()
            .to_owned()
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

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect()
}

fn ids(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|r| r[key].as_str().unwrap().to_owned())
        .collect()
}

/// The shipped worker part's rule ids, in its order.
fn worker_ids() -> Vec<String> {
    overlord_core::prompt_doc::PromptDoc::parse(crate::swarm::brief::BRIEF_TEMPLATE)
        .unwrap()
        .rules
        .into_iter()
        .map(|r| r.id)
        .collect()
}

#[tokio::test]
async fn the_roles_list_each_shipped_stack_its_readers_and_its_sessions() {
    let a = api();
    let roles = a.get("/roles").await;
    let worker = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "worker")
        .unwrap()
        .clone();
    assert_eq!(
        ids(&worker["stack"], "part"),
        [
            "common",
            "merge",
            "peers",
            "delivery-basics",
            "delegate-to-omp",
            "worker"
        ]
    );
    assert_eq!(worker["stack"][0]["position"], json!(1));
    assert_eq!(worker["stack"][0]["usedBy"], json!(6));
    assert_eq!(worker["stack"][1]["usedBy"], json!(4));
    assert_eq!(worker["stack"][2]["usedBy"], json!(5));
    assert_eq!(worker["stack"][3]["usedBy"], json!(3));
    assert_eq!(worker["stack"][4]["usedBy"], json!(2));
    assert_eq!(worker["stack"][4]["scope"], json!("shared"));
    assert_eq!(worker["stack"][5]["scope"], json!("local"));
    assert_eq!(worker["stackEdited"], json!(false));
    assert_eq!(worker["revision"], json!(0));
    assert_eq!(strings(&worker["liveSessions"]), ["Ann", "Bob"]);
    let lead = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "lead")
        .unwrap();
    assert_eq!(strings(&lead["liveSessions"]), ["Lead"]);

    let parts = a.get("/parts").await;
    let merge = parts["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "merge")
        .unwrap();
    assert_eq!(merge["owner"], json!("repo"));
    assert_eq!(merge["scope"], json!("shared"));
    assert_eq!(
        ids(&merge["usedBy"], "role"),
        ["worker", "reviewer", "orchestrator", "sweeper"]
    );
    assert_eq!(merge["edited"], json!(false));
}

#[tokio::test]
async fn a_parts_rules_read_in_order_each_as_a_template_and_rendered_for_a_stand_in() {
    let a = api();
    let list = a.get("/parts/worker/rules").await;
    assert_eq!(ids(&list["rules"], "id"), worker_ids());
    assert_eq!(list["version"], json!(1));
    let peers = a.rule("peers", "peers").await;
    assert_eq!(peers["origin"], json!("repo"));
    assert_eq!(peers["edited"], json!(false));
    assert_eq!(peers["active"], json!(true));
    assert_eq!(peers["place"], json!({ "at": "shipped" }));
    assert!(
        peers["template"]
            .as_str()
            .unwrap()
            .contains("{{ PEERS_START }}")
    );
    let text = peers["text"].as_str().unwrap();
    assert!(
        text.contains("You are Session") && !text.contains("{{"),
        "{text}"
    );
    let part = a.get("/parts/merge").await;
    assert_eq!(part["part"]["kind"], json!("ruled"));
    assert!(part["body"].is_null());
    assert_eq!(part["header"]["edited"], json!(false));
    let gone = a.call(Method::GET, "/parts/nope", None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND, "{}", gone.text);
    let prose = a.get("/parts/lead-personality").await;
    assert_eq!(prose["part"]["kind"], json!("prose"));
    assert!(prose["body"]["template"].as_str().unwrap().len() > 10);
}

/// The folded `/api/rules`: an edit of a worker rule rewrites every brief, tells the session holding a ticket, owes the
/// idle one a re-read, and its delete gives the shipped text back.
#[tokio::test]
async fn a_rule_edit_rebriefs_tells_the_ticket_holder_and_its_delete_gives_the_shipped_text_back() {
    let a = api();
    let repo = a.rule("worker", "memory").await["template"].clone();
    let change = json!({ "op": "editRule", "rule": "memory", "text": "Only {{ MAIN }} merges." });
    let confirm = a.confirm("worker", change).await;
    assert_eq!(confirm, json!({ "revision": 0, "roles": ["worker"] }));
    let set = a
        .ok(
            Method::PUT,
            "/parts/worker/rules/memory",
            Some(json!({ "text": "Only {{ MAIN }} merges.", "confirm": confirm })),
        )
        .await;
    assert_eq!(set["revision"], json!(1));
    assert_eq!(
        set["briefs"],
        json!({ "changed": true, "rebriefed": ["Ann"], "pending": ["Bob"], "pane_gone": [], "version": 2, "error": null })
    );
    assert_eq!(a.told(), ["Ann"]);
    assert!(a.ann_brief().contains("Only Lead merges."));
    let rule = a.rule("worker", "memory").await;
    assert_eq!(rule["edited"], json!(true));
    assert_eq!(rule["text"], json!("Only Lead merges."));
    assert_eq!(rule["repoTemplate"], repo);
    let (subject, verb, target, outcome, detail) = audit_rows(&a.f.open_db()).remove(0);
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str(),
            detail.as_deref()
        ),
        (
            Some("web:user"),
            "part.rule.edit",
            Some("worker/memory"),
            "ok",
            Some("23 bytes")
        )
    );

    let dropped = a
        .ok(
            Method::DELETE,
            "/parts/worker/rules/memory",
            Some(json!({ "confirm": { "revision": 1, "roles": ["worker"] } })),
        )
        .await;
    assert_eq!(dropped["revision"], json!(2));
    assert_eq!(dropped["briefs"]["version"], json!(3));
    let back = a.rule("worker", "memory").await;
    assert_eq!(back["edited"], json!(false));
    assert_eq!(back["template"], repo);
    assert!(!a.ann_brief().contains("Only Lead merges."));
}

#[tokio::test]
async fn a_confirm_whose_revision_or_roles_moved_is_409_and_saves_nothing() {
    let a = api();
    for confirm in [
        json!({ "revision": 3, "roles": ["worker"] }),
        json!({ "revision": 0, "roles": ["worker", "reviewer"] }),
    ] {
        let res = a
            .call(
                Method::PUT,
                "/parts/worker/blocks/footer",
                Some(json!({ "text": "Then stop.", "confirm": confirm })),
            )
            .await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
        assert!(res.error().contains("preview it again"), "{}", res.error());
    }
    assert_eq!(a.get("/parts/worker").await["part"]["revision"], json!(0));
    assert_eq!(a.told(), Vec::<String>::new());
}

/// A preview saves nothing and says who an edit of a shared part reaches: every role reading it, with its rule ids and
/// a diff; the session holding a ticket told now, the idle one at its next dispatch, both at their next start.
#[tokio::test]
async fn a_preview_names_the_roles_and_sessions_a_shared_part_edit_reaches_and_saves_nothing() {
    let a = api();
    let blast = a
        .ok(
            Method::POST,
            "/parts/merge/preview",
            Some(json!({ "change": { "op": "addRule", "id": "house-style", "text": "Write short." } })),
        )
        .await;
    assert_eq!(
        blast["confirm"],
        json!({ "revision": 0, "roles": ["worker", "reviewer", "orchestrator", "sweeper"] })
    );
    assert_eq!(
        ids(&blast["roles"], "role"),
        ["worker", "reviewer", "orchestrator", "sweeper"]
    );
    let worker = &blast["roles"][0];
    assert_eq!(worker["ruleDiff"]["added"], json!(["house-style"]));
    assert!(
        worker["textDiff"]
            .as_str()
            .unwrap()
            .contains("+Write short."),
        "{}",
        worker["textDiff"]
    );
    assert_eq!(strings(&blast["sessions"]["toldNow"]), ["Ann"]);
    assert_eq!(strings(&blast["sessions"]["nextDispatch"]), ["Bob"]);
    assert_eq!(strings(&blast["sessions"]["nextStart"]), ["Ann", "Bob"]);
    assert_eq!(blast["problems"], json!([]));
    assert_eq!(a.get("/parts/merge").await["part"]["revision"], json!(0));
    assert!(!a.assembly("worker").await.contains("house-style"));
}

/// A rule id names one rule of a session's prompt: a rule colliding with another part of a stack shows as a problem in
/// the preview, and its write is refused 422 in the same words.
#[tokio::test]
async fn a_change_bringing_an_id_collision_previews_as_a_problem_and_its_write_is_422() {
    let a = api();
    let change = json!({ "op": "addRule", "id": "ask", "text": "Ask nobody." });
    let blast = a
        .ok(
            Method::POST,
            "/parts/merge/preview",
            Some(json!({ "change": change })),
        )
        .await;
    let problem = &blast["problems"][0];
    assert_eq!(problem["kind"], json!("idCollision"));
    assert_eq!(problem["role"], json!("worker"));
    let res = a
        .call(
            Method::POST,
            "/parts/merge/rules",
            Some(json!({ "id": "ask", "text": "Ask nobody.", "confirm": blast["confirm"] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
    assert!(
        res.error().contains("rule `ask` is in part `merge`"),
        "{}",
        res.error()
    );
    for (body, said) in [
        (json!({ "id": "Bad Id", "text": "x" }), "no rule id"),
        (
            json!({ "id": "x", "text": "<rule id=\"y\">\nx" }),
            "tag lines",
        ),
        (json!({ "id": "x", "text": "{{ NOPE }}" }), "NOPE"),
    ] {
        let mut body = body;
        body["confirm"] = blast["confirm"].clone();
        let res = a.call(Method::POST, "/parts/merge/rules", Some(body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
        assert!(res.error().contains(said), "{said}: {}", res.error());
    }
    assert_eq!(a.get("/parts/merge").await["part"]["revision"], json!(0));
}

/// A shared part forked for one role: the role reads its own copy with its own parts, so its brief stays one text; the
/// other roles read the part.
#[tokio::test]
async fn a_fork_gives_one_role_its_own_copy_in_place_and_leaves_the_others_on_the_shared_part() {
    let a = api();
    let confirm = a
        .confirm("merge", json!({ "op": "fork", "role": "worker" }))
        .await;
    let fork = a
        .ok(
            Method::POST,
            "/parts/merge/fork",
            Some(json!({ "role": "worker", "confirm": confirm })),
        )
        .await;
    assert_eq!(fork["part"], json!("merge-worker"));
    let roles = a.get("/roles").await;
    let worker = &roles["roles"][1];
    assert_eq!(worker["role"], json!("worker"));
    assert_eq!(
        ids(&worker["stack"], "part"),
        [
            "common",
            "peers",
            "delivery-basics",
            "delegate-to-omp",
            "merge-worker",
            "worker"
        ]
    );
    assert_eq!(worker["stackEdited"], json!(true));
    let copy = a.get("/parts/merge-worker").await;
    assert_eq!(copy["part"]["owner"], json!("workspace"));
    assert_eq!(copy["part"]["role"], json!("worker"));
    assert_eq!(
        copy["part"]["forkedFrom"],
        json!({ "part": "merge", "revision": 0, "sourceMoved": false })
    );
    assert_eq!(
        ids(&copy["rules"], "id"),
        ids(&a.get("/parts/merge/rules").await["rules"], "id")
    );
    assert_eq!(
        ids(&a.get("/parts/merge").await["part"]["usedBy"], "role"),
        ["reviewer", "orchestrator", "sweeper"]
    );

    let confirm = json!({ "revision": 1, "roles": ["worker"] });
    a.ok(
        Method::POST,
        "/parts/merge-worker/rules",
        Some(json!({ "id": "own-merge", "text": "Merge alone.", "confirm": confirm })),
    )
    .await;
    assert!(a.assembly("worker").await.contains("Merge alone."));
    assert!(!a.assembly("reviewer").await.contains("Merge alone."));
    let res = a
        .call(
            Method::POST,
            "/parts/common/fork",
            Some(json!({ "role": "worker", "confirm": a.confirm("common", json!({ "op": "reset" })).await })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
}

/// A worker rule promoted into a new shared part: the worker reads it from there, the reviewer now reads it too, and
/// the repo rule is switched off in the worker part, never deleted.
#[tokio::test]
async fn a_promoted_rule_moves_into_a_new_shared_part_the_chosen_roles_read() {
    let a = api();
    let confirm = a.confirm("worker", json!({ "op": "reset" })).await;
    let made = a
        .ok(
            Method::POST,
            "/parts",
            Some(json!({
                "id": "house-rules",
                "title": "House rules",
                "roles": [{ "role": "worker", "position": 3 }, { "role": "reviewer", "position": 3 }],
                "from": { "part": "worker", "rules": ["agent-native-code"] },
                "confirm": confirm,
            })),
        )
        .await;
    assert_eq!(made["part"], json!("house-rules"));
    let part = a.get("/parts/house-rules").await;
    assert_eq!(ids(&part["rules"], "id"), ["agent-native-code"]);
    assert_eq!(part["rules"][0]["origin"], json!("workspace"));
    assert_eq!(ids(&part["part"]["usedBy"], "role"), ["worker", "reviewer"]);
    let source = a.rule("worker", "agent-native-code").await;
    assert_eq!(source["active"], json!(false));
    assert_eq!(source["origin"], json!("repo"));
    let reviewer = a.assembly("reviewer").await;
    assert!(
        reviewer.contains("<rule id=\"agent-native-code\">"),
        "{reviewer}"
    );
    let worker = a.assembly("worker").await;
    assert_eq!(
        worker.matches("<rule id=\"speed-over-history\">").count(),
        1
    );

    let empty = a
        .ok(
            Method::POST,
            "/parts",
            Some(json!({ "id": "house", "title": "House", "roles": [{ "role": "sweeper", "position": 2 }] })),
        )
        .await;
    assert_eq!(empty["revision"], json!(0));
    let taken = a
        .call(
            Method::POST,
            "/parts",
            Some(json!({ "id": "merge", "title": "Merge", "roles": [] })),
        )
        .await;
    assert_eq!(
        taken.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        taken.text
    );
    let gone = a
        .ok(
            Method::DELETE,
            "/parts/house",
            Some(json!({ "confirm": { "revision": 0, "roles": ["sweeper"] } })),
        )
        .await;
    assert_eq!(gone["part"], json!("house"));
    assert_eq!(
        ids(&a.get("/roles").await["roles"][5]["stack"], "part"),
        ["common", "merge", "peers", "sweeper"]
    );
    let again = a.call(Method::GET, "/parts/house", None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND, "{}", again.text);
}

/// Every save is a revision; a restore and a reset are revisions too, and reset gives the shipped part back.
#[tokio::test]
async fn every_save_is_a_revision_and_restore_and_reset_are_revisions_too() {
    let a = api();
    let mut revision = 0;
    for text in ["First header.", "Second header."] {
        let res = a
            .ok(
                Method::PUT,
                "/parts/merge/blocks/header",
                Some(json!({
                    "text": text,
                    "confirm": { "revision": revision, "roles": ["worker", "reviewer", "orchestrator", "sweeper"] },
                    "note": "why",
                })),
            )
            .await;
        revision = res["revision"].as_i64().unwrap();
    }
    assert_eq!(revision, 2);
    let history = a.get("/parts/merge/revisions").await;
    let revisions = history["revisions"].as_array().unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[0]["by"], json!("user"));
    assert_eq!(revisions[0]["note"], json!("why"));
    assert!(
        revisions[0]["source"]
            .as_str()
            .unwrap()
            .contains("First header.")
    );
    let readers = json!(["worker", "reviewer", "orchestrator", "sweeper"]);
    let restored = a
        .ok(
            Method::POST,
            "/parts/merge/restore",
            Some(json!({ "rev": 1, "confirm": { "revision": 2, "roles": readers } })),
        )
        .await;
    assert_eq!(restored["revision"], json!(3));
    assert_eq!(
        a.get("/parts/merge").await["header"]["template"],
        json!("First header.")
    );
    assert!(a.assembly("sweeper").await.contains("First header."));
    let missing = a
        .call(
            Method::POST,
            "/parts/merge/restore",
            Some(json!({ "rev": 9, "confirm": { "revision": 3, "roles": readers } })),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    let reset = a
        .ok(
            Method::POST,
            "/parts/merge/reset",
            Some(json!({ "confirm": { "revision": 3, "roles": readers } })),
        )
        .await;
    assert_eq!(reset["revision"], json!(4));
    let part = a.get("/parts/merge").await;
    assert_eq!(part["part"]["edited"], json!(false));
    assert_eq!(
        a.get("/parts/merge/revisions").await["revisions"][3]["note"],
        json!("reset to shipped")
    );
}

/// A role's stack switches a rule of the common prompt off for that role alone, never the identity rule, and goes back
/// to the shipped stack on reset.
#[tokio::test]
async fn a_stack_switches_a_common_rule_off_for_one_role_and_resets_to_the_shipped_one() {
    let a = api();
    let stack = json!([
        { "part": "common", "disabledRules": ["voice"] },
        { "part": "merge" },
        { "part": "peers" },
        { "part": "sweeper" },
    ]);
    let blast = a
        .ok(
            Method::POST,
            "/roles/sweeper/stack/preview",
            Some(json!({ "includes": stack })),
        )
        .await;
    assert_eq!(
        blast["confirm"],
        json!({ "revision": 0, "roles": ["sweeper"] })
    );
    assert_eq!(blast["roles"][0]["ruleDiff"]["removed"], json!(["voice"]));
    let set = a
        .ok(
            Method::PUT,
            "/roles/sweeper/stack",
            Some(json!({ "includes": stack, "confirm": blast["confirm"] })),
        )
        .await;
    assert_eq!(set["revision"], json!(1));
    assert!(!a.assembly("sweeper").await.contains("<rule id=\"voice\">"));
    assert!(a.assembly("worker").await.contains("<rule id=\"voice\">"));

    let identity = a
        .call(
            Method::PUT,
            "/roles/sweeper/stack",
            Some(json!({
                "includes": [{ "part": "common", "disabledRules": ["session"] }, { "part": "merge" }, { "part": "peers" }, { "part": "sweeper" }],
                "confirm": { "revision": 1, "roles": ["sweeper"] },
            })),
        )
        .await;
    assert_eq!(
        identity.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        identity.text
    );
    assert!(
        identity.error().contains("identity"),
        "{}",
        identity.error()
    );

    let reset = a
        .ok(
            Method::DELETE,
            "/roles/sweeper/stack",
            Some(json!({ "confirm": { "revision": 1, "roles": ["sweeper"] } })),
        )
        .await;
    assert_eq!(reset["revision"], json!(2));
    let sweeper = &a.get("/roles").await["roles"][5];
    assert_eq!(sweeper["stackEdited"], json!(false));
    assert!(a.assembly("sweeper").await.contains("<rule id=\"voice\">"));
}

/// A role's assembly is its prompt file and the same text cut into labelled pieces, the fixed section first and
/// locked, every other piece naming what a write edits.
#[tokio::test]
async fn a_roles_assembly_is_its_prompt_file_cut_into_labelled_editable_pieces() {
    let a = api();
    let lead = a.get("/roles/lead/assembly").await;
    assert_eq!(lead["exact"], json!("overlordOnly"));
    let parts = lead["parts"].as_array().unwrap();
    assert_eq!(parts[0]["source"], json!({ "kind": "overlordFixed" }));
    assert!(parts[0]["editable"].is_null());
    let session = parts
        .iter()
        .find(|p| p["source"]["kind"] == "overlordRule" && p["source"]["id"] == "session")
        .unwrap();
    assert_eq!(
        session["source"],
        json!({ "kind": "overlordRule", "part": "common", "id": "session", "origin": "repo" })
    );
    assert_eq!(
        session["editable"],
        json!({ "part": "common", "block": null, "rule": "session" })
    );
    let body = parts
        .iter()
        .find(|p| p["source"]["part"] == "lead-personality")
        .unwrap();
    assert_eq!(body["source"]["block"], json!("body"));
    let text = lead["text"].as_str().unwrap();
    for p in parts {
        assert!(
            text.contains(p["text"].as_str().unwrap()),
            "{}",
            p["source"]
        );
    }
}
