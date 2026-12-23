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
    api_with(Fixture::new())
}

fn api_with(f: Fixture) -> Api {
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
    deps.web = Some(Fixture::web());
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

fn role_named<'a>(roles: &'a Value, name: &str) -> &'a Value {
    roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == name)
        .unwrap()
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
    assert_eq!(worker["stack"][0]["usedBy"], json!(4));
    assert_eq!(worker["stack"][1]["usedBy"], json!(1));
    assert_eq!(worker["stack"][2]["usedBy"], json!(3));
    assert_eq!(worker["stack"][3]["usedBy"], json!(1));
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
    assert_eq!(ids(&merge["usedBy"], "role"), ["worker"]);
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
    let repo = a.rule("worker", "ticket").await["template"].clone();
    let change = json!({ "op": "editRule", "rule": "ticket", "text": "Only {{ MAIN }} merges." });
    let confirm = a.confirm("worker", change).await;
    assert_eq!(confirm, json!({ "revision": 0, "roles": ["worker"] }));
    let set = a
        .ok(
            Method::PUT,
            "/parts/worker/rules/ticket",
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
    let rule = a.rule("worker", "ticket").await;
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
            Some("worker/ticket"),
            "ok",
            Some("23 bytes")
        )
    );

    let dropped = a
        .ok(
            Method::DELETE,
            "/parts/worker/rules/ticket",
            Some(json!({ "confirm": { "revision": 1, "roles": ["worker"] } })),
        )
        .await;
    assert_eq!(dropped["revision"], json!(2));
    assert_eq!(dropped["briefs"]["version"], json!(3));
    let back = a.rule("worker", "ticket").await;
    assert_eq!(back["edited"], json!(false));
    assert_eq!(back["template"], repo);
    assert!(!a.ann_brief().contains("Only Lead merges."));
}

#[tokio::test]
async fn a_confirm_whose_revision_or_roles_moved_is_409_and_saves_nothing() {
    let a = api();
    for confirm in [
        json!({ "revision": 3, "roles": ["worker"] }),
        json!({ "revision": 0, "roles": ["worker", "orchestrator"] }),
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
        json!({ "revision": 0, "roles": ["worker"] })
    );
    assert_eq!(ids(&blast["roles"], "role"), ["worker"]);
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
        .confirm("delegate-to-omp", json!({ "op": "fork", "role": "worker" }))
        .await;
    let fork = a
        .ok(
            Method::POST,
            "/parts/delegate-to-omp/fork",
            Some(json!({ "role": "worker", "confirm": confirm })),
        )
        .await;
    assert_eq!(fork["part"], json!("delegate-to-omp-worker"));
    let roles = a.get("/roles").await;
    let worker = role_named(&roles, "worker");
    assert_eq!(worker["role"], json!("worker"));
    assert_eq!(
        ids(&worker["stack"], "part"),
        [
            "common",
            "merge",
            "peers",
            "delivery-basics",
            "delegate-to-omp-worker",
            "worker"
        ]
    );
    assert_eq!(worker["stackEdited"], json!(true));
    let copy = a.get("/parts/delegate-to-omp-worker").await;
    assert_eq!(copy["part"]["owner"], json!("workspace"));
    assert_eq!(copy["part"]["role"], json!("worker"));
    assert_eq!(
        copy["part"]["forkedFrom"],
        json!({ "part": "delegate-to-omp", "revision": 0, "sourceMoved": false })
    );
    assert_eq!(
        ids(&copy["rules"], "id"),
        ids(&a.get("/parts/delegate-to-omp/rules").await["rules"], "id")
    );
    assert_eq!(
        ids(
            &a.get("/parts/delegate-to-omp").await["part"]["usedBy"],
            "role"
        ),
        ["lead"]
    );

    let confirm = json!({ "revision": 1, "roles": ["worker"] });
    a.ok(
        Method::POST,
        "/parts/delegate-to-omp-worker/rules",
        Some(json!({ "id": "own-delegate", "text": "Delegate alone.", "confirm": confirm })),
    )
    .await;
    assert!(a.assembly("worker").await.contains("Delegate alone."));
    assert!(!a.assembly("lead").await.contains("Delegate alone."));
    let res = a
        .call(
            Method::POST,
            "/parts/common/fork",
            Some(json!({ "role": "worker", "confirm": a.confirm("common", json!({ "op": "reset" })).await })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
}

/// A worker rule promoted into a new shared part: the worker reads it from there, the orchestrator now reads it too, and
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
                "roles": [{ "role": "worker", "position": 3 }, { "role": "orchestrator", "position": 3 }],
                "from": { "part": "worker", "rules": ["agent-native-code"] },
                "confirm": confirm,
            })),
        )
        .await;
    assert_eq!(made["part"], json!("house-rules"));
    let part = a.get("/parts/house-rules").await;
    assert_eq!(ids(&part["rules"], "id"), ["agent-native-code"]);
    assert_eq!(part["rules"][0]["origin"], json!("workspace"));
    assert_eq!(
        ids(&part["part"]["usedBy"], "role"),
        ["worker", "orchestrator"]
    );
    let source = a.rule("worker", "agent-native-code").await;
    assert_eq!(source["active"], json!(false));
    assert_eq!(source["origin"], json!("repo"));
    let orchestrator = a.assembly("orchestrator").await;
    assert!(
        orchestrator.contains("<rule id=\"agent-native-code\">"),
        "{orchestrator}"
    );
    let worker = a.assembly("worker").await;
    assert_eq!(worker.matches("<rule id=\"agent-native-code\">").count(), 1);

    let empty = a
        .ok(
            Method::POST,
            "/parts",
            Some(json!({ "id": "house", "title": "House", "roles": [{ "role": "orchestrator", "position": 2 }] })),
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
            Some(json!({ "confirm": { "revision": 0, "roles": ["orchestrator"] } })),
        )
        .await;
    assert_eq!(gone["part"], json!("house"));
    assert_eq!(
        ids(
            &role_named(&a.get("/roles").await, "orchestrator")["stack"],
            "part"
        ),
        ["common", "peers", "house-rules", "orchestrator"]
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
                    "confirm": { "revision": revision, "roles": ["worker"] },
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
    let readers = json!(["worker"]);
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
    assert!(a.assembly("worker").await.contains("First header."));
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

/// Each revision carries its part block by block and rule by rule, a switched-off rule included, so a rule's history
/// can be read and restored from it; a prose part's revision carries its text.
#[tokio::test]
async fn a_revision_carries_its_header_footer_and_every_rule_or_its_prose_text() {
    let a = api();
    let readers = json!(["worker"]);
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(
            json!({ "text": "Ready once green.", "confirm": { "revision": 0, "roles": readers } }),
        ),
    )
    .await;
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(json!({ "active": false, "confirm": { "revision": 1, "roles": readers } })),
    )
    .await;
    let history = a.get("/parts/merge/revisions").await;
    let revisions = history["revisions"].as_array().unwrap();
    let ready = |rev: usize| {
        revisions[rev]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!("slot-roles"))
            .cloned()
            .unwrap()
    };
    assert_eq!(ready(0)["template"], json!("Ready once green."));
    assert_eq!(ready(0)["active"], json!(true));
    assert_eq!(ready(0)["edited"], json!(true));
    assert_eq!(ready(1)["template"], json!("Ready once green."));
    assert_eq!(ready(1)["active"], json!(false));
    assert_eq!(
        revisions[1]["header"],
        a.get("/parts/merge").await["header"]["template"]
    );
    assert_eq!(revisions[1]["body"], json!(null));
    assert!(revisions[1]["footer"].is_string());

    a.ok(
        Method::PUT,
        "/parts/lead-personality/blocks/body",
        Some(json!({ "text": "Be brief.", "confirm": { "revision": 0, "roles": ["lead"] } })),
    )
    .await;
    let prose = a.get("/parts/lead-personality/revisions").await;
    assert_eq!(prose["revisions"][0]["body"], json!("Be brief."));
    assert_eq!(prose["revisions"][0]["header"], json!(null));
    assert_eq!(prose["revisions"][0]["rules"], json!([]));
}

/// A rule restored from a revision takes back its text and switch as they were then, and leaves the part's other
/// edits; a rule of the workspace's own written after that revision is deleted by it; a rule neither then nor now is 404.
#[tokio::test]
async fn a_rule_restored_from_a_revision_changes_that_rule_alone() {
    let a = api();
    let readers = json!(["worker"]);
    let confirm = |revision: i64| json!({ "revision": revision, "roles": readers });
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(json!({ "text": "Ready once green.", "confirm": confirm(0) })),
    )
    .await;
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(json!({ "text": "Ready later.", "active": false, "confirm": confirm(1) })),
    )
    .await;
    a.ok(
        Method::PUT,
        "/parts/merge/blocks/header",
        Some(json!({ "text": "Kept header.", "confirm": confirm(2) })),
    )
    .await;
    a.ok(
        Method::POST,
        "/parts/merge/rules",
        Some(json!({ "id": "late-rule", "text": "Written last.", "confirm": confirm(3) })),
    )
    .await;
    let restored = a
        .ok(
            Method::POST,
            "/parts/merge/rules/slot-roles/restore",
            Some(json!({ "rev": 1, "confirm": confirm(4) })),
        )
        .await;
    assert_eq!(restored["revision"], json!(5));
    let part = a.get("/parts/merge").await;
    let rule = |id: &str| {
        part["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == json!(id))
            .cloned()
    };
    let ready = rule("slot-roles").unwrap();
    assert_eq!(ready["template"], json!("Ready once green."));
    assert_eq!(ready["active"], json!(true));
    assert_eq!(part["header"]["template"], json!("Kept header."));
    assert!(rule("late-rule").is_some());
    assert_eq!(
        a.get("/parts/merge/revisions").await["revisions"][4]["note"],
        json!("restore of rule slot-roles from revision 1")
    );

    a.ok(
        Method::POST,
        "/parts/merge/rules/late-rule/restore",
        Some(json!({ "rev": 3, "confirm": confirm(5) })),
    )
    .await;
    assert!(
        a.get("/parts/merge").await["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != json!("late-rule"))
    );
    let missing = a
        .call(
            Method::POST,
            "/parts/merge/rules/never-was/restore",
            Some(json!({ "rev": 1, "confirm": confirm(6) })),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
}

/// A rule restored from a revision takes back its examples, its flag and its place as they were then.
#[tokio::test]
async fn a_rule_restored_from_a_revision_takes_back_its_examples_flag_and_place() {
    let a = api();
    let readers = json!(["worker"]);
    let confirm = |revision: i64| json!({ "revision": revision, "roles": readers });
    a.ok(
        Method::POST,
        "/parts/merge/rules",
        Some(json!({ "id": "house-step", "text": "Order early.", "confirm": confirm(0) })),
    )
    .await;
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(json!({
            "examples": [{ "kind": "pass", "text": "Green, then ready." }],
            "when": "userUnnamed",
            "place": { "at": "first" },
            "confirm": confirm(1),
        })),
    )
    .await;
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(json!({
            "examples": [{ "kind": "fail", "text": "Ready while red." }],
            "when": "always",
            "place": { "at": "after", "rule": "house-step" },
            "confirm": confirm(2),
        })),
    )
    .await;
    let later = a.rule("merge", "slot-roles").await;
    assert_eq!(later["when"], json!("always"));
    assert_eq!(
        later["place"],
        json!({ "at": "after", "rule": "house-step" })
    );
    a.ok(
        Method::POST,
        "/parts/merge/rules/slot-roles/restore",
        Some(json!({ "rev": 2, "confirm": confirm(3) })),
    )
    .await;
    let ready = a.rule("merge", "slot-roles").await;
    assert_eq!(
        ready["examples"],
        json!([{ "kind": "pass", "text": "Green, then ready." }])
    );
    assert_eq!(ready["when"], json!("userUnnamed"));
    assert_eq!(ready["place"], json!({ "at": "first" }));
    let order = ids(&a.get("/parts/merge").await["rules"], "id");
    assert_eq!(order[0], "slot-roles", "{order:?}");
}

/// A rule restore is refused as any write is: a revision the part never had is 404, a prose part (no rules) is 422,
/// and nothing is saved.
#[tokio::test]
async fn a_rule_restore_from_a_missing_revision_is_404_and_on_a_prose_part_422() {
    let a = api();
    let readers = json!(["worker"]);
    a.ok(
        Method::PUT,
        "/parts/merge/rules/slot-roles",
        Some(
            json!({ "text": "Ready once green.", "confirm": { "revision": 0, "roles": readers } }),
        ),
    )
    .await;
    let missing = a
        .call(
            Method::POST,
            "/parts/merge/rules/slot-roles/restore",
            Some(json!({ "rev": 9, "confirm": { "revision": 1, "roles": readers } })),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    assert!(
        missing.error().contains("has no revision 9"),
        "{}",
        missing.error()
    );
    assert_eq!(a.get("/parts/merge").await["part"]["revision"], json!(1));

    a.ok(
        Method::PUT,
        "/parts/lead-personality/blocks/body",
        Some(json!({ "text": "Be brief.", "confirm": { "revision": 0, "roles": ["lead"] } })),
    )
    .await;
    let prose = a
        .call(
            Method::POST,
            "/parts/lead-personality/rules/any-rule/restore",
            Some(json!({ "rev": 1, "confirm": { "revision": 1, "roles": ["lead"] } })),
        )
        .await;
    assert_eq!(
        prose.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        prose.text
    );
    assert!(prose.error().contains("is prose"), "{}", prose.error());
    assert_eq!(
        a.get("/parts/lead-personality").await["part"]["revision"],
        json!(1)
    );
}

/// A role's stack switches a rule of the common prompt off for that role alone, never the identity rule, and goes back
/// to the shipped stack on reset.
#[tokio::test]
async fn a_stack_switches_a_common_rule_off_for_one_role_and_resets_to_the_shipped_one() {
    let a = api();
    let stack = json!([
        { "part": "common", "disabledRules": ["voice"] },
        { "part": "peers" },
        { "part": "orchestrator" },
    ]);
    let blast = a
        .ok(
            Method::POST,
            "/roles/orchestrator/stack/preview",
            Some(json!({ "includes": stack })),
        )
        .await;
    assert_eq!(
        blast["confirm"],
        json!({ "revision": 0, "roles": ["orchestrator"] })
    );
    assert_eq!(blast["roles"][0]["ruleDiff"]["removed"], json!(["voice"]));
    let set = a
        .ok(
            Method::PUT,
            "/roles/orchestrator/stack",
            Some(json!({ "includes": stack, "confirm": blast["confirm"] })),
        )
        .await;
    assert_eq!(set["revision"], json!(1));
    assert!(
        !a.assembly("orchestrator")
            .await
            .contains("<rule id=\"voice\">")
    );
    assert!(a.assembly("worker").await.contains("<rule id=\"voice\">"));

    let identity = a
        .call(
            Method::PUT,
            "/roles/orchestrator/stack",
            Some(json!({
                "includes": [{ "part": "common", "disabledRules": ["session"] }, { "part": "peers" }, { "part": "orchestrator" }],
                "confirm": { "revision": 1, "roles": ["orchestrator"] },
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
            "/roles/orchestrator/stack",
            Some(json!({ "confirm": { "revision": 1, "roles": ["orchestrator"] } })),
        )
        .await;
    assert_eq!(reset["revision"], json!(2));
    let roles = a.get("/roles").await;
    let orchestrator = role_named(&roles, "orchestrator");
    assert_eq!(orchestrator["stackEdited"], json!(false));
    assert!(
        a.assembly("orchestrator")
            .await
            .contains("<rule id=\"voice\">")
    );
}

/// A role's prompt is what every session of it runs with: the bearer and a client token, which a session can read off
/// the host, neither set a stack nor create a part (409, nothing written); previews stay theirs; the user's signed-in
/// panel does both.
#[tokio::test]
async fn only_the_users_signed_in_panel_sets_a_stack_or_creates_a_part() {
    let a = api();
    let stack = json!([
        { "part": "common", "disabledRules": ["voice"] },
        { "part": "peers" },
        { "part": "orchestrator" },
    ]);
    let user = crate::store::tokens::mint_user_token(&a.f.open_db(), "laptop", T0).unwrap();
    let project = format!("project={}", KEY.replace('/', "%2F"));
    let stack_set =
        json!({ "includes": stack, "confirm": { "revision": 0, "roles": ["orchestrator"] } });
    let part = json!({ "id": "house", "title": "House", "roles": [{ "role": "orchestrator", "position": 2 }] });
    for who in [As::Bearer, As::Header(format!("Bearer {user}"))] {
        let preview = send(
            &a.app,
            Method::POST,
            &format!("/api/roles/orchestrator/stack/preview?{project}"),
            &who,
            Some(&json!({ "includes": stack }).to_string()),
        )
        .await;
        assert_eq!(preview.status, StatusCode::OK, "{}", preview.text);
        for (method, path, body) in [
            (Method::PUT, "/roles/orchestrator/stack", &stack_set),
            (Method::POST, "/parts", &part),
        ] {
            let refused = send(
                &a.app,
                method,
                &format!("/api{path}?{project}"),
                &who,
                Some(&body.to_string()),
            )
            .await;
            assert_eq!(
                refused.status,
                StatusCode::CONFLICT,
                "{path}: {}",
                refused.text
            );
            assert_eq!(
                refused.error(),
                "only the user's signed-in panel changes a role's prompt: Settings → Roles"
            );
        }
    }
    assert_eq!(
        role_named(&a.get("/roles").await, "orchestrator")["stackEdited"],
        json!(false)
    );
    assert_eq!(
        a.call(Method::GET, "/parts/house", None).await.status,
        StatusCode::NOT_FOUND
    );
    a.ok(Method::PUT, "/roles/orchestrator/stack", Some(stack_set))
        .await;
    a.ok(Method::POST, "/parts", Some(part)).await;
}

/// A role's assembly is its prompt file and the same text cut into labelled pieces, after its MCP server's texts: the
/// fixed section first and locked, every other piece naming what a write edits.
#[tokio::test]
async fn a_roles_assembly_is_its_prompt_file_cut_into_labelled_editable_pieces() {
    let a = api();
    let lead = a.get("/roles/lead/assembly").await;
    assert_eq!(lead["exact"], json!("overlordOnly"));
    let all = lead["parts"].as_array().unwrap();
    let parts: Vec<&Value> = all
        .iter()
        .skip_while(|p| p["generated"] == "mcpInstructions" || p["generated"] == "tools")
        .collect();
    assert!(
        all.len() > parts.len() + 1,
        "the server's instructions and tools come first"
    );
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
    for p in &parts {
        assert!(
            text.contains(p["text"].as_str().unwrap()),
            "{}",
            p["source"]
        );
    }
}

/// The texts overlord writes for a role, which no setting edits: its MCP server's instructions and tools ahead of the
/// prompt file, the fixed section first in it, the peers rule; listed in the role's reading order, each read-only.
#[tokio::test]
async fn a_roles_generated_texts_are_listed_in_reading_order_and_read_only() {
    let a = api();
    let roles = a.get("/roles").await;
    let role = |name: &str| {
        roles["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == name)
            .unwrap()
            .clone()
    };
    let worker = role("worker");
    assert_eq!(
        ids(&worker["generated"], "what"),
        ["mcpInstructions", "tools", "fixed", "peers"]
    );
    assert_eq!(worker["generated"][0]["at"], json!({ "at": "beforeStack" }));
    assert_eq!(worker["generated"][2]["at"], json!({ "at": "first" }));
    assert_eq!(
        worker["generated"][3]["at"],
        json!({ "at": "rule", "part": "peers", "rule": "peers" })
    );
    assert_eq!(
        ids(&role("lead")["generated"], "what"),
        ["mcpInstructions", "tools", "fixed"]
    );

    let assembly = a.get("/roles/worker/assembly").await;
    let parts = assembly["parts"].as_array().unwrap();
    let instructions = crate::profile::Role::Builder.instructions();
    assert_eq!(
        parts[0],
        json!({
            "source": { "kind": "overlordMcpInstructions", "server": "overlord" },
            "text": instructions,
            "editable": null,
            "generated": "mcpInstructions",
        })
    );
    let tools: Vec<&str> = parts
        .iter()
        .filter(|p| p["generated"] == "tools")
        .map(|p| p["source"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(json!(tools.len()), worker["generated"][1]["size"]);
    assert!(
        tools.contains(&"subject_note") && !tools.contains(&"merge_call"),
        "{tools:?}"
    );
    assert!(!assembly["text"].as_str().unwrap().contains(instructions));
    let fixed = &parts[1 + tools.len()];
    assert_eq!(fixed["source"], json!({ "kind": "overlordFixed" }));
    assert_eq!(fixed["generated"], json!("fixed"));
    let peers = parts.iter().find(|p| p["generated"] == "peers").unwrap();
    assert_eq!(peers["source"]["id"], json!("peers"));
    assert!(peers["editable"].is_null());
    assert!(
        peers["text"]
            .as_str()
            .unwrap()
            .contains("You are Session. Never take another name.")
    );
    assert!(
        parts
            .iter()
            .filter(|p| p["generated"].is_null())
            .all(|p| !p["editable"].is_null()),
        "a setting's text names what edits it"
    );

    assert_eq!(a.rule("peers", "peers").await["generated"], json!("peers"));
    assert!(a.rule("worker", "ask").await["generated"].is_null());
    let summaries = a.get("/parts").await;
    let counts = |id: &str| {
        summaries["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["counts"]["generated"]
            .clone()
    };
    assert_eq!(
        (counts("peers"), counts("worker"), counts("merge")),
        (json!(1), json!(0), json!(0))
    );

    let peers_confirm = a
        .confirm(
            "peers",
            json!({ "op": "addRule", "id": "house-style", "text": "Write short." }),
        )
        .await;
    let res = a
        .call(
            Method::PUT,
            "/parts/peers/rules/peers",
            Some(json!({ "active": false, "confirm": peers_confirm })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
    assert!(
        res.error()
            .contains("rule `peers` of part `peers` holds overlord's generated peers text"),
        "{}",
        res.error()
    );
    assert_eq!(a.get("/parts/peers").await["part"]["revision"], json!(0));

    let confirm = a
        .confirm(
            "worker",
            json!({ "op": "addRule", "id": "house-style", "text": "Write short." }),
        )
        .await;
    for (method, path, body, said) in [
        (
            Method::PUT,
            "/parts/worker/rules/ask",
            json!({ "text": "Ask {{ MAIN }}. {{ PEERS_START }}" }),
            "rule `ask` of part `worker` would place {{ PEERS_START }}",
        ),
        (
            Method::POST,
            "/parts/worker/rules",
            json!({ "id": "house-style", "text": "{{ PEERS_START }}" }),
            "rule `house-style` of part `worker` would place {{ PEERS_START }}",
        ),
        (
            Method::POST,
            "/parts/worker/rules",
            json!({ "id": "house-style", "text": "Write short.", "examples": [{ "kind": "pass", "text": "{{PEERS_START}}" }] }),
            "rule `house-style` of part `worker` would place {{ PEERS_START }}",
        ),
        (
            Method::PUT,
            "/parts/worker/blocks/header",
            json!({ "text": "Read this. {{ PEERS_START }}" }),
            "the header of part `worker` would place {{ PEERS_START }}",
        ),
    ] {
        let mut body = body;
        body["confirm"] = confirm.clone();
        let res = a.call(method, path, Some(body)).await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}: {}",
            res.text
        );
        assert!(res.error().contains(said), "{said}: {}", res.error());
    }
    assert_eq!(a.get("/parts/worker").await["part"]["revision"], json!(0));

    let off = a
        .call(
            Method::PUT,
            "/roles/worker/stack",
            Some(json!({
                "includes": [
                    { "part": "common" },
                    { "part": "merge" },
                    { "part": "peers", "disabledRules": ["peers"] },
                    { "part": "delivery-basics" },
                    { "part": "delegate-to-omp" },
                    { "part": "worker" },
                ],
                "confirm": { "revision": 0, "roles": ["worker"] },
            })),
        )
        .await;
    assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", off.text);
    assert!(
        off.error().contains(
            "rule `peers` of part `peers` holds overlord's generated peers text: the worker stack cannot switch it off"
        ),
        "{}",
        off.error()
    );
    let dropped = a
        .call(
            Method::PUT,
            "/roles/worker/stack",
            Some(json!({
                "includes": [
                    { "part": "common" },
                    { "part": "merge" },
                    { "part": "delivery-basics" },
                    { "part": "delegate-to-omp" },
                    { "part": "worker" },
                ],
                "confirm": { "revision": 0, "roles": ["worker"] },
            })),
        )
        .await;
    assert_eq!(
        dropped.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        dropped.text
    );
    assert!(
        dropped
            .error()
            .contains("rule `peers` of part `peers` holds overlord's generated peers text"),
        "{}",
        dropped.error()
    );
}

/// A worker stack that switched the peers rule (part `peers`) off before it became read-only stays as it is: the worker's
/// other rules and its stack are still edited, and only a new switch-off is refused.
#[tokio::test]
async fn a_stack_saved_with_peers_off_keeps_working_and_only_a_new_switch_off_is_refused() {
    let a = api();
    let saved = json!([
        { "part": "common", "disabledRules": [] },
        { "part": "merge", "disabledRules": [] },
        { "part": "peers", "disabledRules": ["peers"] },
        { "part": "delivery-basics", "disabledRules": [] },
        { "part": "delegate-to-omp", "disabledRules": [] },
        { "part": "worker", "disabledRules": [] },
    ]);
    a.f.open_db()
        .conn()
        .execute(
            "INSERT INTO role_stacks (workspace, role, includes, set_ts) VALUES (?, 'worker', ?, ?)",
            rusqlite::params![KEY, saved.to_string(), T0],
        )
        .unwrap();
    assert!(!a.assembly("worker").await.contains("<rule id=\"peers\">"));
    let rule = a
        .ok(
            Method::PUT,
            "/parts/worker/rules/ticket",
            Some(json!({ "text": "Only {{ MAIN }} merges.", "confirm": { "revision": 0, "roles": ["worker"] } })),
        )
        .await;
    assert_eq!(rule["revision"], json!(1));
    let mut kept = saved.clone();
    kept[1]["disabledRules"] = json!(["slot-roles"]);
    let confirm = a
        .ok(
            Method::POST,
            "/roles/worker/stack/preview",
            Some(json!({ "includes": kept })),
        )
        .await["confirm"]
        .clone();
    a.ok(
        Method::PUT,
        "/roles/worker/stack",
        Some(json!({ "includes": kept, "confirm": confirm })),
    )
    .await;
    let shipped = json!([
        { "part": "common" },
        { "part": "merge" },
        { "part": "peers" },
        { "part": "delivery-basics" },
        { "part": "delegate-to-omp" },
        { "part": "worker" },
    ]);
    let reset = a
        .ok(
            Method::POST,
            "/roles/worker/stack/preview",
            Some(json!({ "includes": shipped })),
        )
        .await;
    assert_eq!(
        reset["roles"][0]["ruleDiff"]["added"],
        json!(["peers", "slot-roles"])
    );
}

/// A workspace edit of the peers rule saved before it became read-only, as part `peers`'s layer and its revision 1.
fn legacy_peers_edit(a: &Api) {
    use overlord_core::prompt_layer::{Layer, Origin, Place, RuleLayer};
    let row = RuleLayer {
        id: "peers".to_owned(),
        origin: Origin::Repo,
        text: Some("{{ PEERS_START }}\nOld edit.".to_owned()),
        active: true,
        examples: None,
        when: None,
        place: Place::Shipped,
        base_after: None,
        base_hash: None,
        told_hash: None,
        set_ts: T0,
    };
    let db = a.f.open_db();
    db.conn()
        .execute(
            "INSERT INTO part_rules (workspace, part, id, origin, text, active, set_ts) VALUES (?, 'peers', 'peers', 'repo', ?, 1, ?)",
            rusqlite::params![KEY, row.text, T0],
        )
        .unwrap();
    let layer = Layer {
        rules: vec![row],
        ..Layer::default()
    };
    db.conn()
        .execute(
            "INSERT INTO part_revisions (workspace, part, rev, snapshot, by, ts) VALUES (?, 'peers', 1, ?, 'user', ?)",
            rusqlite::params![KEY, serde_json::to_string(&layer).unwrap(), T0],
        )
        .unwrap();
}

/// A peers edit saved before stays as it is while the part's other rules are edited; it cannot be changed, its delete
/// works, and a restore that would bring it back is refused.
#[tokio::test]
async fn a_peers_edit_saved_before_stays_until_deleted_and_no_restore_brings_it_back() {
    let a = api();
    legacy_peers_edit(&a);
    let confirm = |revision: i64| {
        json!({
            "revision": revision,
            "roles": ["worker", "documentalist", "orchestrator"],
        })
    };
    let added = a
        .ok(
            Method::POST,
            "/parts/peers/rules",
            Some(json!({ "id": "house-style", "text": "Write short.", "confirm": confirm(1) })),
        )
        .await;
    assert_eq!(added["revision"], json!(2));
    let changed = a
        .call(
            Method::PUT,
            "/parts/peers/rules/peers",
            Some(json!({ "text": "{{ PEERS_START }}\nNew edit.", "confirm": confirm(2) })),
        )
        .await;
    assert_eq!(
        changed.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        changed.text
    );
    assert!(
        changed
            .error()
            .contains("holds overlord's generated peers text"),
        "{}",
        changed.error()
    );
    let deleted = a
        .ok(
            Method::DELETE,
            "/parts/peers/rules/peers",
            Some(json!({ "confirm": confirm(2) })),
        )
        .await;
    assert_eq!(deleted["revision"], json!(3));
    assert!(!a.assembly("worker").await.contains("Old edit."));
    let restored = a
        .call(
            Method::POST,
            "/parts/peers/restore",
            Some(json!({ "rev": 1, "confirm": confirm(3) })),
        )
        .await;
    assert_eq!(
        restored.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        restored.text
    );
    assert!(
        restored
            .error()
            .contains("holds overlord's generated peers text"),
        "{}",
        restored.error()
    );
    assert_eq!(a.get("/parts/peers").await["part"]["revision"], json!(3));
}

/// A rule restore that would bring back a peers edit deleted since is refused like a whole-part restore, and saves
/// nothing.
#[tokio::test]
async fn a_rule_restore_never_brings_a_deleted_peers_edit_back() {
    let a = api();
    legacy_peers_edit(&a);
    let confirm = |revision: i64| {
        json!({
            "revision": revision,
            "roles": ["worker", "documentalist", "orchestrator"],
        })
    };
    a.ok(
        Method::DELETE,
        "/parts/peers/rules/peers",
        Some(json!({ "confirm": confirm(1) })),
    )
    .await;
    let restored = a
        .call(
            Method::POST,
            "/parts/peers/rules/peers/restore",
            Some(json!({ "rev": 1, "confirm": confirm(2) })),
        )
        .await;
    assert_eq!(
        restored.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        restored.text
    );
    assert!(
        restored
            .error()
            .contains("holds overlord's generated peers text"),
        "{}",
        restored.error()
    );
    assert_eq!(a.get("/parts/peers").await["part"]["revision"], json!(2));
    assert!(!a.assembly("worker").await.contains("Old edit."));
}

/// One role whose prompt does not render (a workspace text written around the checks) leaves the roles list whole: that
/// role says why and lists only the texts outside its prompt file.
#[tokio::test]
async fn a_role_whose_prompt_does_not_render_leaves_the_roles_list_whole() {
    let a = api();
    a.f.open_db()
        .conn()
        .execute(
            "INSERT INTO part_rules (workspace, part, id, origin, text, active, set_ts) VALUES (?, 'orchestrator', 'broken', 'workspace', '{{ NOPE }}', 1, ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let roles = a.get("/roles").await;
    let role = |name: &str| {
        roles["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == name)
            .unwrap()
            .clone()
    };
    let orchestrator = role("orchestrator");
    assert!(
        orchestrator["promptError"]
            .as_str()
            .unwrap()
            .contains("NOPE"),
        "{}",
        orchestrator["promptError"]
    );
    assert_eq!(
        ids(&orchestrator["generated"], "what"),
        ["mcpInstructions", "tools"]
    );
    let worker = role("worker");
    assert!(worker["promptError"].is_null());
    assert_eq!(
        ids(&worker["generated"], "what"),
        ["mcpInstructions", "tools", "fixed", "peers"]
    );
}

/// A stack naming a part the workspace no longer has (a shipped part a release renamed) leaves the roles list whole: the
/// entry is listed missing, the role's prompt says why it does not render, and a stack without the entry saves.
#[tokio::test]
async fn a_stack_naming_a_missing_part_lists_it_missing_and_saves_without_it() {
    let a = api();
    let left = json!([{ "part": "common" }, { "part": "peers" }, { "part": "orchestrator" }]);
    let mut stale = left.as_array().unwrap().clone();
    stale.insert(
        1,
        json!({ "part": "retired-part", "disabledRules": ["gate"] }),
    );
    a.f.open_db()
        .conn()
        .execute(
            "INSERT INTO role_stacks (workspace, role, includes, base_hash, set_ts) VALUES (?, 'orchestrator', ?, NULL, ?)",
            rusqlite::params![KEY, Value::Array(stale).to_string(), T0],
        )
        .unwrap();

    let roles = a.get("/roles").await;
    let roles = roles["roles"].as_array().unwrap();
    assert_eq!(roles.len(), 4);
    let orchestrator = roles.iter().find(|r| r["role"] == "orchestrator").unwrap();
    assert_eq!(
        orchestrator["stack"][1],
        json!({ "state": "missing", "part": "retired-part", "position": 2, "disabledRules": ["gate"] })
    );
    assert_eq!(orchestrator["stack"][2]["state"], json!("present"));
    assert_eq!(orchestrator["stack"][2]["title"], json!("Peers"));
    assert_eq!(orchestrator["stack"][2]["position"], json!(3));
    assert!(
        orchestrator["promptError"]
            .as_str()
            .unwrap()
            .contains("retired-part"),
        "{}",
        orchestrator["promptError"]
    );
    for role in roles.iter().filter(|r| r["role"] != "orchestrator") {
        assert!(role["promptError"].is_null(), "{role}");
        assert!(
            role["stack"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["state"] == "present"),
            "{role}"
        );
    }

    let blast = a
        .ok(
            Method::POST,
            "/roles/orchestrator/stack/preview",
            Some(json!({ "includes": left })),
        )
        .await;
    assert!(blast["problems"].as_array().unwrap().is_empty(), "{blast}");
    a.ok(
        Method::PUT,
        "/roles/orchestrator/stack",
        Some(json!({ "includes": left, "confirm": blast["confirm"] })),
    )
    .await;
    let roles = a.get("/roles").await;
    let orchestrator = roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == "orchestrator")
        .unwrap()
        .clone();
    assert!(orchestrator["promptError"].is_null(), "{orchestrator}");
    assert_eq!(
        ids(&orchestrator["stack"], "part"),
        ["common", "peers", "orchestrator"]
    );
}

fn role_of<'v>(roles: &'v Value, role: &str) -> &'v Value {
    roles["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["role"] == role)
        .unwrap()
}

fn api_with_role_efforts(efforts: &Value) -> Api {
    let mut f = Fixture::new();
    let catalog = f.world.state_dir().join("role-catalog.json");
    std::fs::write(&catalog, json!({ "efforts": efforts }).to_string()).unwrap();
    f.env = f
        .env
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
    api_with(f)
}

/// Each role lists its model and effort and what a new session of it starts on; a write sets one role's, a role
/// following the main session's picks up a change of the main session's, and a refused model saves nothing.
#[tokio::test]
async fn a_role_s_model_and_effort_are_read_and_set_through_the_roles_api() {
    let a = api_with_role_efforts(&json!({
        "p/main": ["medium", "xhigh", "high"],
        "p/main:high": ["super-fast"],
        "p/none": []
    }));
    assert_eq!(
        role_of(&a.get("/roles").await, "worker")["model"],
        json!({ "model": null, "effort": null, "startsOn": null })
    );
    a.ok(
        Method::PUT,
        "/roles/lead/model",
        Some(json!({ "model": "p/main", "effort": "medium" })),
    )
    .await;
    let roles = a.get("/roles").await;
    assert_eq!(
        role_of(&roles, "worker")["model"],
        json!({
            "model": null, "effort": null, "startsOn": "p/main:medium",
            "startsOnModel": "p/main", "startsOnEffort": "medium"
        })
    );

    let set = a
        .ok(
            Method::PUT,
            "/roles/orchestrator/model",
            Some(
                json!({ "model": "p/main:high", "effort": null, "configuredEffort": "super-fast" }),
            ),
        )
        .await;
    assert_eq!(
        set,
        json!({
            "model": "p/main:high", "effort": null, "configuredEffort": "super-fast",
            "startsOn": "p/main:high:super-fast", "startsOnModel": "p/main:high",
            "startsOnEffort": "super-fast"
        })
    );
    let (_, verb, target, _, _) = audit_rows(&a.f.open_db()).remove(0);
    assert_eq!(
        (verb.as_str(), target.as_deref()),
        ("role.model.set", Some("orchestrator"))
    );

    let choice = a
        .ok(
            Method::PUT,
            "/roles/worker/model",
            Some(json!({ "model": null, "effort": "high" })),
        )
        .await;
    assert_eq!(choice["startsOn"], "p/main:high");
    assert_eq!(choice["startsOnModel"], "p/main");
    assert_eq!(choice["startsOnEffort"], "high");

    for body in [
        json!({ "model": null, "effort": null, "configuredEffort": "super-fast" }),
        json!({ "model": "p/main:medium", "effort": null }),
        json!({ "model": "p/main:high", "effort": "medium" }),
        json!({ "model": "p/main:high", "effort": null, "configuredEffort": "inherit" }),
        json!({ "model": "p/removed", "effort": null }),
    ] {
        let refused = a.call(Method::PUT, "/roles/worker/model", Some(body)).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }

    let invalid_legacy = a
        .call(
            Method::PUT,
            "/roles/orchestrator/model",
            Some(json!({ "model": "p/main:high", "effort": "super-fast" })),
        )
        .await;
    assert_eq!(invalid_legacy.status, StatusCode::BAD_REQUEST);

    a.ok(
        Method::PUT,
        "/roles/documentalist/model",
        Some(json!({ "model": "p/none", "effort": null })),
    )
    .await;
    let roles = a.get("/roles").await;
    assert_eq!(role_of(&roles, "orchestrator")["model"], set);
    assert_eq!(role_of(&roles, "worker")["model"], choice);
    assert_eq!(
        role_of(&roles, "documentalist")["model"]["startsOn"],
        "p/none"
    );

    a.ok(
        Method::PUT,
        "/roles/lead/model",
        Some(json!({ "model": "p/none", "effort": null })),
    )
    .await;
    let roles = a.get("/roles").await;
    let worker = &role_of(&roles, "worker")["model"];
    assert_eq!(worker["effort"], "high");
    assert_eq!(worker["startsOn"], Value::Null);
    assert!(worker.get("startsOnModel").is_none());
    assert!(worker.get("startsOnEffort").is_none());
    assert!(
        worker["launchError"]
            .as_str()
            .unwrap()
            .contains("does not support")
    );
}

#[tokio::test]
async fn a_removed_model_stays_configured_but_is_not_previewed_as_a_launch_choice() {
    let a = api_with_role_efforts(&json!({ "p/old": [] }));
    a.ok(
        Method::PUT,
        "/roles/worker/model",
        Some(json!({ "model": "p/old", "effort": null })),
    )
    .await;
    for contents in [r#"{"efforts":{}}"#, "catalog discovery failed"] {
        std::fs::write(a.f.world.state_dir().join("role-catalog.json"), contents).unwrap();
        let roles = a.get("/roles").await;
        let saved = &role_of(&roles, "worker")["model"];
        assert_eq!(saved["model"], "p/old");
        assert_eq!(saved["startsOn"], Value::Null);
        assert!(saved.get("startsOnModel").is_none());
        assert!(saved["launchError"].as_str().unwrap().contains("p/old"));
    }
}

#[tokio::test]
async fn role_effort_persistent_round_trips_without_extending_the_legacy_enum() {
    let a = api_with_role_efforts(&json!({ "openai-codex/gpt-6.2-sol": ["persistent"] }));
    let body = json!({
        "model": "openai-codex/gpt-6.2-sol", "effort": null, "configuredEffort": "persistent"
    });
    let saved = a
        .ok(Method::PUT, "/roles/lead/model", Some(body.clone()))
        .await;
    assert_eq!(saved["effort"], Value::Null);
    assert_eq!(saved["configuredEffort"], "persistent");
    let roles = a.get("/roles").await;
    assert_eq!(role_of(&roles, "lead")["model"], saved);
    let worker = &role_of(&roles, "worker")["model"];
    assert_eq!(worker["startsOn"], "openai-codex/gpt-6.2-sol:persistent");
    assert_eq!(worker["startsOnModel"], "openai-codex/gpt-6.2-sol");
    assert_eq!(worker["startsOnEffort"], "persistent");
    let mut conflicting = body;
    conflicting["effort"] = json!("high");
    assert_eq!(
        a.call(Method::PUT, "/roles/lead/model", Some(conflicting))
            .await
            .status,
        StatusCode::CONFLICT,
    );
}
