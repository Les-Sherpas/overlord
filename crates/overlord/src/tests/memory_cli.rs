//! `overlord memory init|retain|recall|search` over the three `memory.backend`s, in-process over a world's own db: the
//! local index answers without any model (the test process never loads one: keyword search only), `off` refuses and
//! writes nothing, and `search` shows the scores a recall ranked by. The Hindsight verbs are `tests/hindsight.rs`.

use overlord_core::state::StateDir;
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::Value;

use crate::cli::registry;
use crate::config::stored::{MEMORY_BACKEND, MEMORY_SESSIONS};
use crate::store::stored::store_value;

const KEY: &str = "/w";

/// A world whose db holds workspace `/w` with two tickets and one note, its backend set when `backend` is given.
fn world(backend: Option<&str>) -> World {
    let world = World::new();
    let dir = StateDir::resolve(&world.env).unwrap();
    let db = Db::open(&overlord_db::path_in(dir.path()), &world.env).unwrap();
    db.conn()
        .execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1);
             INSERT INTO subjects (workspace, slug, title, body, created_ts) VALUES
               ('/w', 'fix-lock', 'Fix the dispatch lock', 'Dispatch takes a per-repo lock so two worktrees never race.', 5),
               ('/w', 'add-nav', 'Add the chat navigator', 'Titles for each message.', 6);
             INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES
               ('/w', 'fix-lock', 'Ann', 'Chose a per-repo lock over a global one.', 7);",
        )
        .unwrap();
    if let Some(backend) = backend {
        store_value(&db, KEY, MEMORY_BACKEND, backend, 0.0).unwrap();
    }
    world
}

fn run(world: &World, argv: &[&str]) -> (i32, Value) {
    let argv: Vec<String> = argv.iter().map(|a| (*a).to_owned()).collect();
    let registry = registry(&world.env).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = registry.run(&argv, &world.env, &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    let body = serde_json::from_str(&out).unwrap_or(Value::String(out));
    (code, body)
}

fn docs_held(world: &World) -> i64 {
    let dir = StateDir::resolve(&world.env).unwrap();
    let db = Db::open(&overlord_db::path_in(dir.path()), &world.env).unwrap();
    db.conn()
        .query_row("SELECT count(*) FROM memory_docs", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn the_default_backend_is_local_and_init_indexes_the_records_without_a_model() {
    let world = world(None);
    let (code, out) = run(&world, &["memory", "init", "--project", KEY]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["backend"], "local");
    assert_eq!(out["docs"]["inserted"], 3);
    assert_eq!(out["not_embedded"], 3);
    assert_eq!(
        out["embeddings"],
        "skipped: local models do not run under test"
    );
    assert_eq!(docs_held(&world), 3);
}

#[test]
fn recall_answers_in_the_shape_hindsight_does_and_search_shows_the_scores() {
    let world = world(Some("local"));
    run(&world, &["memory", "init", "--project", KEY]);
    let (code, out) = run(
        &world,
        &[
            "memory",
            "recall",
            "--project",
            KEY,
            "--query",
            "why a per-repo lock",
        ],
    );
    assert_eq!(code, 0, "{out}");
    let first = &out[0];
    assert_eq!(first["type"], "note");
    assert_eq!(first["document_id"], "note/1");
    assert!(first["text"].as_str().unwrap().contains("per-repo lock"));
    assert!(
        first["tags"]
            .as_array()
            .unwrap()
            .contains(&Value::from("subject:fix-lock"))
    );
    assert!(first.get("occurred_start").is_some());

    let (code, shown) = run(
        &world,
        &[
            "memory",
            "search",
            "--project",
            KEY,
            "--query",
            "per-repo lock",
            "--limit",
            "2",
        ],
    );
    assert_eq!(code, 0, "{shown}");
    assert_eq!(
        shown["vector"],
        "skipped: local models do not run under test"
    );
    assert_eq!(shown["docs"], 3);
    let hits = shown["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["lexical"]["rank"], 1);
    assert!(hits[0]["lexical"]["bm25"].as_f64().unwrap() >= 0.0);
    assert_eq!(hits[0]["vector"], Value::Null);
}

#[test]
fn search_keeps_same_basename_transcripts_distinct_and_removal_only_drops_one() {
    let world = world(None);
    let dir = StateDir::resolve(&world.env).unwrap();
    let db = Db::open(&overlord_db::path_in(dir.path()), &world.env).unwrap();
    store_value(&db, KEY, MEMORY_SESSIONS, "on", 0.0).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let [first, _second] = ["synthetic-amber", "synthetic-violet"].map(|name| {
        let folder = temp.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("transcript.jsonl");
        let transcript = serde_json::json!({
            "type": "message",
            "message": {"role": "assistant", "content": format!("heliotrope {name} ").repeat(25)}
        });
        std::fs::write(&path, transcript.to_string()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, session_file, created_ts)
                 VALUES (?, ?, 'worker', ?, 1)",
                rusqlite::params![KEY, name, path.to_str().unwrap()],
            )
            .unwrap();
        path
    });
    let (code, out) = run(&world, &["memory", "init", "--project", KEY]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["transcripts"], 2);
    assert_eq!(
        out["docs"]["inserted"], 7,
        "three records and two chunks per transcript"
    );

    let search = || {
        let (code, result) = run(
            &world,
            &[
                "memory",
                "search",
                "--project",
                KEY,
                "--query",
                "heliotrope",
            ],
        );
        assert_eq!(code, 0, "{result}");
        result
    };
    let result = search();
    let hits = result["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2, "{result}");
    assert_ne!(hits[0]["document_id"], hits[1]["document_id"]);
    for hit in hits {
        let id = hit["document_id"].as_str().unwrap();
        assert!(id.ends_with("/transcript.jsonl:1"), "{id}");
        assert!(!id.contains("synthetic-"), "{id}");
    }
    let violet = hits
        .iter()
        .find(|h| h["text"].as_str().unwrap().contains("synthetic-violet"))
        .unwrap()["document_id"]
        .clone();
    std::fs::remove_file(first).unwrap();
    let (code, out) = run(&world, &["memory", "init", "--project", KEY]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["docs"]["deleted"], 2);
    let result = search();
    let hits = result["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{result}");
    assert_eq!(hits[0]["document_id"], violet);
    assert!(
        hits[0]["text"]
            .as_str()
            .unwrap()
            .contains("synthetic-violet")
    );
}

#[test]
fn recall_keeps_only_the_tagged_hits_and_a_token_budget_cuts_the_rest() {
    let world = world(None);
    run(&world, &["memory", "init", "--project", KEY]);
    let (_, tagged) = run(
        &world,
        &[
            "memory",
            "recall",
            "--project",
            KEY,
            "--query",
            "lock navigator",
            "--tag",
            "subject:add-nav",
        ],
    );
    let texts: Vec<&str> = tagged
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        vec!["[add-nav] Add the chat navigator\nTitles for each message."]
    );
    let (_, cut) = run(
        &world,
        &[
            "memory",
            "recall",
            "--project",
            KEY,
            "--query",
            "lock navigator",
            "--max-tokens",
            "1",
        ],
    );
    assert_eq!(
        cut.as_array().unwrap().len(),
        1,
        "the first hit is always kept"
    );
}

#[test]
fn retain_stores_a_document_a_recall_finds_and_the_same_id_replaces_it() {
    let world = world(Some("local"));
    let note = world.dir.path().join("note.txt");
    let retain = |text: &str| {
        std::fs::write(&note, text).unwrap();
        run(
            &world,
            &[
                "memory",
                "retain",
                "--project",
                KEY,
                "--file",
                note.to_str().unwrap(),
                "--document-id",
                "decision-1",
                "--context",
                "deploys",
                "--tag",
                "decision",
            ],
        )
    };
    let (code, out) = retain("Deploys wait for the user's review.");
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["documents"], serde_json::json!(["decision-1"]));
    let (_, found) = run(
        &world,
        &[
            "memory",
            "recall",
            "--project",
            KEY,
            "--query",
            "deploys review",
            "--tag",
            "decision",
        ],
    );
    assert_eq!(
        found[0]["text"],
        "deploys\nDeploys wait for the user's review."
    );
    assert_eq!(found[0]["document_id"], "retain/decision-1");
    retain("Deploys go out on fridays.");
    let (_, found) = run(
        &world,
        &[
            "memory",
            "recall",
            "--project",
            KEY,
            "--query",
            "deploys",
            "--tag",
            "decision",
        ],
    );
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["text"], "deploys\nDeploys go out on fridays.");
}

#[test]
fn a_retain_that_waits_embeds_what_it_can_and_one_that_does_not_queues_an_index_pass() {
    let world = world(None);
    let note = world.dir.path().join("n.txt");
    std::fs::write(&note, "a fact").unwrap();
    let args = [
        "memory",
        "retain",
        "--project",
        KEY,
        "--file",
        note.to_str().unwrap(),
    ];
    let (code, queued) = run(&world, &args);
    assert_eq!(code, 0, "{queued}");
    assert!(queued.get("embedded").is_none());
    let dir = StateDir::resolve(&world.env).unwrap();
    let db = Db::open(&overlord_db::path_in(dir.path()), &world.env).unwrap();
    let jobs: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM jobs WHERE type='memory.index'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jobs, 1);
    let mut waited = args.to_vec();
    waited.push("--wait");
    let (_, out) = run(&world, &waited);
    assert_eq!(out["embedded"], 0);
    assert_eq!(
        out["embeddings"],
        "skipped: local models do not run under test"
    );
}

#[test]
fn retained_texts_without_an_id_never_replace_each_other_and_the_same_text_is_stored_once() {
    let world = world(None);
    let note = world.dir.path().join("n.txt");
    let retain = |text: &str| {
        std::fs::write(&note, text).unwrap();
        run(
            &world,
            &[
                "memory",
                "retain",
                "--project",
                KEY,
                "--file",
                note.to_str().unwrap(),
            ],
        )
        .1
    };
    let first = retain("Backups run at three.");
    let second = retain("Releases go out on fridays.");
    assert_ne!(first["documents"], second["documents"]);
    assert_eq!(
        retain("Backups run at three.")["documents"],
        first["documents"]
    );
    assert_eq!(docs_held(&world), 2);
}

#[test]
fn retain_refuses_an_item_without_content_and_a_document_id_holding_a_hash() {
    let world = world(None);
    let items = world.dir.path().join("items.json");
    std::fs::write(&items, r#"[{"text": "no content field"}]"#).unwrap();
    let (code, out) = run(
        &world,
        &[
            "memory",
            "retain",
            "--project",
            KEY,
            "--file",
            items.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 1);
    assert!(
        out["error"]
            .as_str()
            .unwrap()
            .contains("non-empty `content`"),
        "{out}"
    );
    std::fs::write(&items, "a fact").unwrap();
    let (code, out) = run(
        &world,
        &[
            "memory",
            "retain",
            "--project",
            KEY,
            "--file",
            items.to_str().unwrap(),
            "--document-id",
            "a#b",
        ],
    );
    assert_eq!(code, 1);
    assert!(
        out["error"].as_str().unwrap().contains("holds `#`"),
        "{out}"
    );
    assert_eq!(docs_held(&world), 0);
}

#[test]
fn off_refuses_every_verb_and_writes_nothing() {
    let world = world(Some("off"));
    let note = world.dir.path().join("n.txt");
    std::fs::write(&note, "a fact").unwrap();
    for argv in [
        vec!["memory", "init", "--project", KEY],
        vec![
            "memory",
            "retain",
            "--project",
            KEY,
            "--file",
            note.to_str().unwrap(),
        ],
        vec!["memory", "recall", "--project", KEY, "--query", "lock"],
        vec!["memory", "search", "--project", KEY, "--query", "lock"],
    ] {
        let (code, out) = run(&world, &argv);
        assert_eq!(code, 1, "{argv:?}: {out}");
        assert!(
            out["error"]
                .as_str()
                .unwrap()
                .contains("memory.backend is off"),
            "{out}"
        );
    }
    assert_eq!(docs_held(&world), 0);
    let dir = StateDir::resolve(&world.env).unwrap();
    let db = Db::open(&overlord_db::path_in(dir.path()), &world.env).unwrap();
    let jobs: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jobs, 0);
}

#[test]
fn search_is_the_local_indexs_alone() {
    let world = world(Some("hindsight"));
    let (code, out) = run(
        &world,
        &["memory", "search", "--project", KEY, "--query", "lock"],
    );
    assert_eq!(code, 1);
    assert!(
        out["error"]
            .as_str()
            .unwrap()
            .contains("Hindsight bank returns none"),
        "{out}"
    );
}

mod hooks {
    use std::sync::Arc;

    use overlord_core::FixedClock;

    use super::*;
    use crate::memory::hooks::{MemoryHooks, RetainOutcome};
    use crate::rpc::fake::FakeHost;
    use crate::store::tickets::{Closed, Ticket};
    use crate::swarm::Swarm;
    use crate::swarm::hooks::Hooks;
    use crate::swarm::tickets::CloseHook;

    fn closed() -> Closed {
        Closed {
            ticket: Ticket {
                slug: "fix-lock".to_owned(),
                id: Some("B".to_owned()),
                title: "Fix the dispatch lock".to_owned(),
                body: String::new(),
                session: Some("Ann".to_owned()),
                pane: None,
                home: None,
                tab: None,
                level: overlord_core::levels::Level::None,
                repo: None,
                worktree: None,
                branch: None,
                created: None,
                closed: None,
                project: None,
                follows: None,
                placement: None,
            },
            by: "the user".to_owned(),
            why: String::new(),
            was_head: false,
        }
    }

    /// A swarm over a fresh in-memory db that holds workspace `key`, with `backend` stored when given.
    fn swarm(world: &World, key: &str, backend: Option<&str>) -> Swarm {
        let swarm = Swarm::of(
            overlord_db::testdb(),
            &world.env,
            Arc::new(FixedClock::new(1_800_000_000.0)),
            Arc::new(FakeHost::down()),
        )
        .unwrap();
        {
            let db = swarm.db.lock().unwrap();
            db.conn()
                .execute(
                    "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 1, 1)",
                    [key],
                )
                .unwrap();
            if let Some(backend) = backend {
                store_value(&db, key, MEMORY_BACKEND, backend, 0.0).unwrap();
            }
        }
        swarm
    }

    fn jobs(swarm: &Swarm) -> Vec<(String, String)> {
        let db = swarm.db.lock().unwrap();
        db.conn()
            .prepare("SELECT type, payload FROM jobs ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[tokio::test]
    async fn a_close_on_the_local_backend_queues_one_index_pass_however_many_close() {
        let world = world(None);
        let swarm = swarm(&world, "/perso/workspace", None);
        for _ in 0..3 {
            RetainOutcome
                .run(&swarm, "/perso/workspace", &closed())
                .await
                .unwrap();
        }
        assert_eq!(
            jobs(&swarm),
            vec![(
                "memory.index".to_owned(),
                r#"{"key":"/perso/workspace"}"#.to_owned()
            )]
        );
    }

    #[tokio::test]
    async fn a_close_queues_nothing_when_off_or_for_a_test_key_and_a_hindsight_outcome_when_hindsight()
     {
        let world = world(None);
        let off = swarm(&world, "/perso/workspace", Some("off"));
        RetainOutcome
            .run(&off, "/perso/workspace", &closed())
            .await
            .unwrap();
        assert_eq!(jobs(&off).len(), 0);
        let test_key = swarm(&world, "/test/workspace", None);
        RetainOutcome
            .run(&test_key, "/test/workspace", &closed())
            .await
            .unwrap();
        assert_eq!(jobs(&test_key).len(), 0);
        let remote = swarm(&world, "/perso/workspace", Some("hindsight"));
        RetainOutcome
            .run(&remote, "/perso/workspace", &closed())
            .await
            .unwrap();
        assert_eq!(jobs(&remote)[0].0, "hindsight.retain");
    }

    #[tokio::test]
    async fn a_dispatch_recalls_from_the_local_index_and_nothing_when_off_or_hooks_are_off() {
        let world = world(None);
        let hooks = MemoryHooks::of(&world.env).unwrap();
        let block = hooks
            .context_block(
                KEY,
                "Fix the dispatch lock\nKeep the per-repo lock for dispatch.",
            )
            .await
            .unwrap();
        assert!(block.contains("Workspace memory (local index"), "{block}");
        assert!(
            block.contains("- [fix-lock] Fix the dispatch lock"),
            "{block}"
        );
        assert!(!block.contains("navigator"), "{block}");
        assert_eq!(
            hooks
                .context_block(KEY, "zzzz nothing matches")
                .await
                .unwrap(),
            ""
        );
        assert_eq!(hooks.context_block("/test/w", "lock").await.unwrap(), "");

        let silenced =
            MemoryHooks::of(&world.env.clone().with("OVERLORD_HINDSIGHT", "off")).unwrap();
        assert_eq!(silenced.context_block(KEY, "lock").await.unwrap(), "");
        assert!(!silenced.hooks_enabled(KEY));

        let off = super::world(Some("off"));
        let hooks = MemoryHooks::of(&off.env).unwrap();
        assert_eq!(hooks.context_block(KEY, "lock").await.unwrap(), "");
        assert_eq!(docs_held(&off), 0, "off indexes nothing");
    }
}
