//! The bank id, the mcp.json endpoint and `!` headers, the REST shapes retain and
//! recall send, the failure mode a verb refuses with, and the items `memory retain` builds. The server is a route on
//! the world's network counting the requests it gets.
//!
//! Translated: "bank" (4), "calls" (4), "items" (2), and from "hooks" the `hooks_enabled` case ("are off for a test
//! key and for `OVERLORD_HINDSIGHT=off`"). Left out, each "Task 5 of layer 18" (they need the swarm's hook seam, the
//! daemon's `queue_retain` and job tables from layers 10 and 11, and `hindsight::{hooks, handlers}`): from "hooks" the
//! four cases of `contextBlock`/`onCreate`/`onDone`; the three "handler" cases.
//!
//! New: the exact wire bodies of `ensure_bank`, the Authorization header from the `!` command, the transport and
//! schema errors, an empty 2xx body, and `overlord memory init|retain|recall` through the registry with `HOME`
//! pointing at an mcp.json (TS has no test of the verbs).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::cli::registry;
use crate::hindsight::bank::{
    Bank, ItemOptions, TIMEOUT, VERB_TIMEOUT, as_verb, bank_id, bank_summary, hooks_enabled,
    items_from, recall_fields,
};
use crate::rpc::fake::FakeHost;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::Env;
use overlord_core::exec::FakeExec;
use overlord_core::http::{HttpClient, HttpRoute};
use overlord_testkit::{World, fake_origin, json_reply};
use serde_json::{Map, Value, json};

/// The server and the world pointing at it.
struct Suite {
    requests: Arc<AtomicUsize>,
    origin: String,
    world: World,
    config: PathBuf,
}

fn config_for(url: &str) -> Value {
    json!({"mcpServers": {"hindsight": {
        "headers": {"Authorization": "!printf 'Bearer k'"},
        "url": url,
    }}})
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let requests = Arc::new(AtomicUsize::new(0));
        let origin = fake_origin();
        let counted = Arc::clone(&requests);
        world.env.http_routes().serve(
            &origin,
            HttpRoute::from_fn(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                json_reply(200, &[], br#"{"ok":true}"#.to_vec())
            }),
        );
        let config = world.root().join("mcp.json");
        let suite = Suite {
            requests,
            origin,
            world,
            config,
        };
        suite.write_config(&config_for(&suite.url()));
        suite
    }

    fn url(&self) -> String {
        format!("{}/mcp/overlord-test/", self.origin)
    }

    fn write_config(&self, cfg: &Value) {
        std::fs::write(&self.config, cfg.to_string()).unwrap();
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    fn bank(&self) -> Bank {
        Bank {
            http: HttpClient::new(&self.world.env).unwrap(),
            exec: Arc::new(FakeExec::new()),
            config: self.config.clone(),
            overlord_exe: "/bin/overlord".to_owned(),
        }
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

mod bank {
    use super::*;

    #[test]
    fn names_a_bank_from_the_key_never_the_keys_slashes() {
        assert_eq!(bank_id("/perso/workspace"), "overlord-perso-workspace");
        assert_eq!(bank_id("/test/workspace"), "overlord-test-workspace");
    }

    /// `/a-b/c` and `/a/b-c` name one bank: the second workspace is refused, never handed the first one's memory.
    #[test]
    fn refuses_a_workspace_whose_bank_is_another_workspaces() {
        let db = overlord_db::testdb();
        let fields = WorkspaceFields::default();
        init_workspace(&db, "/a-b/c", "Lead", 0.0, &fields).unwrap();
        assert_eq!(
            init_workspace(&db, "/a/b-c", "Lead", 0.0, &fields).unwrap_err(),
            overlord_core::Error::refused(
                "workspace /a/b-c would share the memory bank overlord-a-b-c of /a-b/c"
            )
        );
        init_workspace(&db, "/a-b/c", "Lead", 1.0, &fields).unwrap();
        init_workspace(&db, "/a/b", "Lead", 1.0, &fields).unwrap();
    }
}

mod calls {
    use super::*;

    #[test]
    fn prints_the_fields_that_are_set_in_order() {
        let results = vec![
            object(
                json!({"document_id": "d", "occurred_end": "z", "tags": [], "text": "t", "type": ""}),
            ),
            object(json!({"text": "u"})),
            object(json!({"text": "v", "tags": {}, "occurred_start": 0.0})),
        ];
        let out = recall_fields(&results);
        assert_eq!(
            out,
            vec![
                json!({"text": "t", "document_id": "d"}),
                json!({"text": "u"}),
                json!({"text": "v", "tags": {}}),
            ]
        );
        assert_eq!(
            overlord_core::json::stringify(&out[0]),
            r#"{"text":"t","document_id":"d"}"#
        );
    }

    #[test]
    fn puts_the_bank_id_first_in_memory_init() {
        let out = bank_summary("/perso/workspace", json!({"ticket": "m"})).unwrap();
        assert_eq!(
            overlord_core::json::stringify(&out),
            r#"{"bank":"overlord-perso-workspace","ticket":"m"}"#
        );
    }

    #[tokio::test]
    async fn refuses_a_missing_server_with_the_mcp_readers_text() {
        let s = Suite::new();
        s.write_config(&json!({"mcpServers": {}}));
        let err = as_verb(s.bank().ensure_bank("/perso/workspace").await.unwrap_err());
        assert!(err.is_refusal());
        assert_eq!(
            err.message(),
            format!("no 'hindsight' server with a url in {}", s.config.display())
        );
    }
}

mod items {
    use super::*;

    #[test]
    fn takes_plain_text_as_one_item() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        std::fs::write(&file, "  hello world  ").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let tag = strings(&["b", "a"]);
        let got = items_from(
            &text,
            &ItemOptions {
                tag: &tag,
                ..ItemOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            got,
            vec![json!({"content": "  hello world  ", "tags": ["a", "b"]})]
        );
    }

    #[test]
    fn takes_a_json_list_document_id_only_for_a_single_item_tags_merged() {
        let one = json!([{"content": "x", "tags": ["z"]}]).to_string();
        let tag = strings(&["a"]);
        let got = items_from(
            &one,
            &ItemOptions {
                document_id: Some("doc-1"),
                context: Some("c"),
                tag: &tag,
            },
        )
        .unwrap();
        assert_eq!(
            got,
            vec![
                json!({"content": "x", "tags": ["a", "z"], "context": "c", "document_id": "doc-1"})
            ]
        );
        // `tags` stays where the item had it; `document_id` and `context` follow the item's own keys.
        assert_eq!(
            overlord_core::json::stringify(&got[0]),
            r#"{"content":"x","tags":["a","z"],"document_id":"doc-1","context":"c"}"#
        );
        let two = json!([{"content": "x"}, {"content": "y"}]).to_string();
        let got = items_from(
            &two,
            &ItemOptions {
                document_id: Some("doc-2"),
                ..ItemOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            got,
            vec![
                json!({"content": "x", "tags": []}),
                json!({"content": "y", "tags": []})
            ]
        );
    }

    #[test]
    fn refuses_a_list_holding_anything_but_objects_and_keeps_an_own_document_id_and_context() {
        let err = items_from(r"[1]", &ItemOptions::default()).unwrap_err();
        assert_eq!(err.message(), "--file: every item is a JSON object");
        // A JSON value that is not a list is plain text.
        assert_eq!(
            items_from("42", &ItemOptions::default()).unwrap(),
            vec![json!({"content": "42", "tags": []})]
        );
        let kept = items_from(
            r#"[{"content":"x","document_id":"mine","context":"own"}]"#,
            &ItemOptions {
                document_id: Some("other"),
                context: Some("c"),
                tag: &[],
            },
        )
        .unwrap();
        assert_eq!(
            kept,
            vec![json!({"content": "x", "document_id": "mine", "context": "own", "tags": []})]
        );
    }
}

mod hooks {
    use super::*;
    use crate::hindsight::hooks::HindsightHooks;
    use crate::jobs::queue::queue_retain;
    use crate::memory::hooks::RetainOutcome;
    use crate::store::tickets::{Closed, Ticket};
    use crate::swarm::Swarm;
    use crate::swarm::hooks::Hooks;
    use crate::swarm::tickets::CloseHook;
    use overlord_core::FixedClock;

    #[test]
    fn are_off_for_a_test_key_and_for_overlord_hindsight_off() {
        let env = Env::empty();
        assert!(!hooks_enabled(&env, "/test/workspace"));
        assert!(hooks_enabled(&env, "/perso/workspace"));
        assert!(!hooks_enabled(
            &env.with("OVERLORD_HINDSIGHT", "off"),
            "/perso/workspace"
        ));
    }

    fn closed(session: Option<&str>) -> Closed {
        Closed {
            ticket: Ticket {
                slug: "s-one".to_owned(),
                id: Some("B".to_owned()),
                title: "First".to_owned(),
                body: String::new(),
                session: session.map(str::to_owned),
                pane: None,
                home: None,
                tab: None,
                level: overlord_core::levels::Level::None,
                repo: None,
                worktree: None,
                branch: None,
                created: None,
                closed: None,
                placement: overlord_core::placement::PlacementInputs::default(),
            },
            by: "the user".to_owned(),
            why: String::new(),
            was_head: false,
        }
    }

    /// `onDone`'s retain, as the close hook: one `hindsight.retain` job, the outcome under one document per ticket.
    #[tokio::test]
    async fn queue_the_closed_outcome_under_one_document_per_ticket() {
        let world = World::new();
        let env = world.env.clone();
        let swarm = Swarm::of(
            overlord_db::testdb(),
            &env,
            Arc::new(FixedClock::new(1_800_000_000.0)),
            Arc::new(FakeHost::down()),
        )
        .unwrap();
        {
            let db = swarm.db.lock().unwrap();
            db.conn()
                .execute(
                    "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/perso/workspace', 1, 1)",
                    [],
                )
                .unwrap();
            crate::store::stored::store_value(
                &db,
                "/perso/workspace",
                crate::config::stored::MEMORY_BACKEND,
                "hindsight",
                0.0,
            )
            .unwrap();
        }
        RetainOutcome
            .run(&swarm, "/perso/workspace", &closed(Some("Ann")))
            .await
            .unwrap();
        RetainOutcome
            .run(&swarm, "/perso/workspace", &closed(Some("Ann")))
            .await
            .unwrap();
        let rows: Vec<(String, String)> = {
            let db = swarm.db.lock().unwrap();
            db.conn()
                .prepare("SELECT type, payload FROM jobs ORDER BY id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(rows.len(), 2, "one job per close: {rows:?}");
        assert_eq!(rows[0].0, "hindsight.retain");
        let payload: Value = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(
            payload,
            json!({
                "key": "/perso/workspace",
                "items": [{
                    "content": "Subject [s-one] \"First\" was completed by session Ann.",
                    "context": "overlord subject outcome",
                    "document_id": "subject/s-one",
                    "tags": ["kind:subject-outcome", "subject:s-one", "session:Ann"],
                }],
            })
        );
    }

    /// The swarm's hooks hand a workspace on the Hindsight backend to the bank's own hooks: its facts, its header.
    #[tokio::test]
    async fn a_hindsight_workspaces_dispatch_recalls_from_its_bank() {
        let s = Suite::new();
        use_hindsight(&s.world.env);
        // No `!` header: the suite's exec runs nothing.
        s.write_config(&json!({"mcpServers": {"hindsight": {"url": s.url()}}}));
        s.world.env.http_routes().serve(
            &s.origin,
            HttpRoute::from_fn(|_| {
                json_reply(200, &[], br#"{"results":[{"text":"fact one"}]}"#.to_vec())
            }),
        );
        let hooks = crate::memory::hooks::MemoryHooks::over(
            &s.world.env,
            HindsightHooks::over(&s.world.env, s.bank()),
        );
        let block = hooks
            .context_block("/perso/workspace", "dispatch")
            .await
            .unwrap();
        assert!(block.contains("Workspace memory (Hindsight"), "{block}");
        assert!(block.contains("- fact one"), "{block}");
    }

    #[test]
    fn an_unheld_ticket_is_outcome_with_no_session_tag() {
        let item = crate::hindsight::hooks::outcome_item(&closed(None).ticket);
        assert_eq!(
            item["content"],
            json!("Subject [s-one] \"First\" was completed by session None.")
        );
        assert_eq!(
            item["tags"],
            json!(["kind:subject-outcome", "subject:s-one"])
        );
    }

    /// `queueRetain` never fails: a queue that cannot be written is logged and the close goes on.
    #[test]
    fn lose_the_fact_when_the_queue_cannot_be_written() {
        let world = World::new();
        let db = overlord_db::testdb();
        db.conn().execute_batch("DROP TABLE jobs").unwrap();
        let hooks = HindsightHooks::of(&world.env).unwrap();
        let queued = queue_retain(
            &db,
            &hooks,
            "/perso/workspace",
            vec![json!({ "content": "x" })],
            "retain x",
            0.0,
        );
        assert_eq!(queued, None);
    }

    /// Hooks off for a test key: nothing is queued, nothing is recalled.
    #[tokio::test]
    async fn are_no_op_for_a_test_key() {
        let s = Suite::new();
        install_config(&s);
        let hooks = HindsightHooks::of(&s.world.env).unwrap();
        assert_eq!(
            hooks.context_block("/test/workspace", "q").await.unwrap(),
            ""
        );
        assert_eq!(s.requests(), 0);
    }
}

mod handler {
    use super::*;
    use crate::hindsight::handlers::{hindsight_handlers, hindsight_retain};
    use crate::jobs::JobDeps;
    use overlord_core::FixedClock;

    fn deps(env: &Env) -> JobDeps {
        let clock: Arc<dyn overlord_core::Clock> = Arc::new(FixedClock::new(1_800_000_000.0));
        JobDeps {
            db: Arc::new(Mutex::new(overlord_db::testdb())),
            notify: Arc::new(crate::notice::RecordingNotify::default()),
            env: env.clone(),
            clock,
            rpc: Arc::new(FakeHost::down()),
        }
    }

    #[tokio::test]
    async fn refuses_a_payload_without_a_key_and_items() {
        let s = Suite::new();
        let e = hindsight_retain(Map::new(), deps(&s.world.env))
            .await
            .unwrap_err();
        assert!(
            e.message().contains("payload needs a key and items"),
            "{e:?}"
        );
    }

    #[test]
    fn is_the_table_the_registry_runs() {
        let names: Vec<&str> = hindsight_handlers().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["hindsight.retain"]);
    }
}

/// `overlord <argv>` in-process over the suite's world: its exit code, stdout and stderr.
fn run(s: &Suite, argv: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = argv.iter().map(|a| (*a).to_owned()).collect();
    let registry = registry(&s.world.env).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = registry.run(&argv, &s.world.env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// The suite's mcp.json where the verbs read it: `<agent dir>/mcp.json`.
fn install_config(s: &Suite) {
    let dir = overlord_core::version::agent_dir(&s.world.env);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mcp.json"), config_for(&s.url()).to_string()).unwrap();
    use_hindsight(&s.world.env);
}

/// Workspace `/perso/workspace` of the world's db set to the Hindsight backend (`memory.backend` defaults to local).
fn use_hindsight(env: &Env) {
    let dir = overlord_core::state::StateDir::resolve(env).unwrap();
    let db = overlord_db::Db::open(&overlord_db::path_in(dir.path()), env).unwrap();
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO workspaces (key, created_ts, updated_ts) VALUES ('/perso/workspace', 1, 1)",
            [],
        )
        .unwrap();
    crate::store::stored::store_value(
        &db,
        "/perso/workspace",
        crate::config::stored::MEMORY_BACKEND,
        "hindsight",
        0.0,
    )
    .unwrap();
}

mod verbs {
    use super::*;

    #[test]
    fn a_missing_mcp_json_is_the_verbs_error_too() {
        let s = Suite::new();
        use_hindsight(&s.world.env);
        let (code, out, _) = run(&s, &["memory", "init", "--project", "/perso/workspace"]);
        assert_eq!(code, 1);
        let body: Value = serde_json::from_str(&out).unwrap();
        assert!(
            body["error"].as_str().unwrap().contains(
                &*overlord_core::version::agent_dir(&s.world.env)
                    .join("mcp.json")
                    .to_string_lossy()
            ),
            "{out}"
        );
    }
}

#[test]
fn the_verb_timeout_outlasts_a_hooks() {
    assert!(VERB_TIMEOUT > TIMEOUT);
}
