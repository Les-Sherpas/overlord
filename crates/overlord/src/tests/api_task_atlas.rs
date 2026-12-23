//! Dependency Atlas through the owner HTTP route, using only invented tickets and records.

use std::collections::BTreeSet;
use std::path::Path;

use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::github::{CheckRead, CheckState, CiCheck, PrState};
use overlord_db::{Db, SCHEMA_VERSION};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::params;
use serde_json::{Value, json};

use super::api_support::{Answer, As, Fixture, KEY, T0, app, send, send_with, sign_in};
use crate::api::auth::sessions::create_session;
use crate::lenses::questions::{Question, QuestionKind};
use crate::plugins::api::PLUGIN_HEADER;
use crate::plugins::frame::PluginGrant;
use crate::plugins::grants::{self, Components};
use crate::plugins::loader::{LoadedPlugin, PluginSource, PluginState};
use crate::plugins::manifest::{ContractVersion, PluginManifestV1};
use crate::store::asks::{self, AskState};
use crate::store::blockers::{self, BlockerKind, NewBlocker};
use crate::store::projects::ProjectPick;
use crate::store::task_deps;
use crate::store::task_link_checks::{self, TrunkCiKind};
use crate::store::task_links::{self, How};
use crate::store::tickets::{self, NewTicket};
use crate::store::tokens::{issue_condition_token, mint_session_token, mint_user_token};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::start::set_pending;

const OTHER: &str = "/test/workspace/atlas-other";
const ATLAS: &str = "/api/tasks/atlas";
const NOW: f64 = T0 + 60.0;
const PR: &str = "https://github.com/atlas-example/imaginary/pull/42";
const TITLE_CANARY: &str = "HIDDEN_ATLAS_TITLE";
const ARG_CANARY: &str = "HIDDEN_ATLAS_ARGUMENT";
const PROSE_CANARY: &str = "HIDDEN_ATLAS_PROSE";
const BODY_LIMIT: usize = 2 * 1024 * 1024;
const BRANCH_HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MAIN_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const QUEUE_CANDIDATE: &str = "cccccccccccccccccccccccccccccccccccccccc";
const CHECK_CANARY: &str = "Synthetic owner-reader check";

struct World {
    app: Router,
    db: Db,
    owner: As,
    fixture: Fixture,
    frame_cap: String,
}

impl World {
    fn new() -> Self {
        let fixture = Fixture::new();
        let db = fixture.open_db();
        init_workspace(&db, OTHER, "AnotherMain", T0, &WorkspaceFields::default()).unwrap();
        let mut deps = fixture.deps_at(NOW);
        deps.web = Some(Fixture::web());
        let owner = As::Session(sign_in(&db, NOW));
        let (_cookie, frame_session) = create_session(&db, "user", NOW).unwrap();
        let root = fixture.world.root().join("synthetic-atlas-plugin");
        let web = root.join("web");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("fixture.txt"), "Invented plugin screen").unwrap();
        let manifest = PluginManifestV1 {
            contract: ContractVersion { major: 1, minor: 0 },
            screens: Vec::new(),
            permissions: Vec::new(),
            settings: Vec::new(),
        };
        let plugin = LoadedPlugin {
            id: "atlas-fixture".into(),
            name: "Invented Atlas plugin".into(),
            version: "1".into(),
            description: None,
            root,
            enabled: true,
            dev: false,
            source: PluginSource::Npm,
            state: PluginState::Ok(manifest.clone()),
        };
        let key = grants::grant_key(&manifest.permissions, &Components::read(&plugin.root));
        grants::allow(&db, &plugin.id, &key, T0).unwrap();
        deps.plugins.listed.put(NOW, &[plugin]);
        let frame_cap = deps
            .plugins
            .capabilities
            .mint(
                PluginGrant {
                    plugin: "atlas-fixture".into(),
                    version: "1".into(),
                    web_dir: web,
                    network_origins: Vec::new(),
                    dev: false,
                },
                &frame_session.id,
                NOW,
            )
            .unwrap();
        Self {
            app: app(deps),
            db,
            owner,
            fixture,
            frame_cap,
        }
    }

    async fn get(&self, path: &str) -> Answer {
        send(&self.app, Method::GET, path, &self.owner, None).await
    }

    async fn sample(&self, workspace: &str) -> Answer {
        let reply = self.get(&scoped(ATLAS, workspace)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
        assert_eq!(reply.header("cache-control"), Some("private, no-store"));
        assert_eq!(reply.json()["workspace"], workspace);
        reply
    }

    async fn snapshot(&self, workspace: &str) -> Value {
        let body = self.sample(workspace).await.json();
        assert_eq!(body["kind"], "snapshot", "{body}");
        body
    }

    fn ticket(&self, slug: &str, title: &str, session: Option<&str>, project: Option<&str>) {
        seed_ticket(&self.db, KEY, slug, title, session, project);
    }

    fn card(&self, slug: &str, name: &str, target: &str) -> i64 {
        self.card_with(slug, name, Some(target), None, "Ann")
    }

    fn card_with(
        &self,
        slug: &str,
        name: &str,
        target: Option<&str>,
        detail: Option<&str>,
        raised_by: &str,
    ) -> i64 {
        raise_card(&self.db, KEY, slug, name, target, detail, raised_by)
    }

    fn catalog_merge(&self, slug: &str) -> i64 {
        self.card(slug, "probe:pr-merged", &json!({"pr": PR}).to_string())
    }

    fn own_pr(&self, slug: &str, slot_no: Option<i64>) {
        task_links::upsert(
            &self.db,
            KEY,
            &task_links::Row {
                slug,
                repo: "atlas-example/imaginary",
                pr: 42,
                state: PrState::Open,
                head: "feat/imaginary",
                how: How::Branch,
                slot_no,
                repo_id: Some(702),
            },
            T0,
        )
        .unwrap();
    }
}

fn scoped(path: &str, workspace: &str) -> String {
    format!(
        "{path}?project={}",
        utf8_percent_encode(workspace, NON_ALPHANUMERIC)
    )
}

fn bearer(token: &str) -> As {
    As::Header(format!("Bearer {token}"))
}

fn seed_ticket(
    db: &Db,
    workspace: &str,
    slug: &str,
    title: &str,
    session: Option<&str>,
    project: Option<&str>,
) {
    tickets::add(
        db,
        workspace,
        &NewTicket {
            slug,
            title,
            session,
            project: project.map(|key| ProjectPick {
                key,
                title: Some("Invented release"),
            }),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
}

fn raise_card(
    db: &Db,
    workspace: &str,
    slug: &str,
    name: &str,
    target: Option<&str>,
    detail: Option<&str>,
    raised_by: &str,
) -> i64 {
    let (id, made) = blockers::raise(
        db,
        workspace,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name,
            target,
            prose: PROSE_CANARY,
            detail,
            owner: None,
            raised_by,
            next_ts: Some(T0 + 1.0), // due, not settled
            every_s: Some(30.0),
        },
        T0,
    )
    .unwrap();
    assert!(made);
    id
}

fn list<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value[field].as_array().unwrap().as_slice()
}

fn task<'a>(value: &'a Value, slug: &str) -> &'a Value {
    list(value, "tasks")
        .iter()
        .find(|t| t["slug"] == slug)
        .unwrap_or_else(|| panic!("missing task {slug}"))
}

fn key<'a>(value: &'a Value, slug: &str) -> &'a str {
    task(value, slug)["task_key"].as_str().unwrap()
}

fn relation<'a>(value: &'a Value, from: &str, to: &str) -> &'a Value {
    list(value, "relationships")
        .iter()
        .find(|r| r["prerequisite"] == from && r["waiter"] == to)
        .unwrap_or_else(|| panic!("missing relationship {from} -> {to}"))
}

fn binding_for(value: &Value, id: i64) -> (&str, &Value) {
    let reference = json!({"kind": "blocker", "workspace": KEY, "id": format!("B{id}")});
    list(value, "relationships")
        .iter()
        .find_map(|r| {
            list(r, "bindings")
                .iter()
                .find(|b| b["read_ref"] == reference)
                .map(|b| (r["prerequisite"].as_str().unwrap(), b))
        })
        .unwrap_or_else(|| panic!("missing binding with ref B{id}"))
}

fn blockage<'a>(value: &'a Value, key: &str) -> &'a Value {
    list(value, "blockages")
        .iter()
        .find(|b| b["blockage_key"] == key)
        .unwrap()
}

fn targets<'a>(value: &'a Value, from: &str) -> BTreeSet<&'a str> {
    list(value, "relationships")
        .iter()
        .filter(|r| r["prerequisite"] == from)
        .map(|r| r["waiter"].as_str().unwrap())
        .collect()
}

fn assert_over_limit(answer: &Answer, workspace: &str) {
    let body = answer.json();
    assert_eq!(
        body,
        json!({ "kind": "over_limit", "workspace": workspace, "as_of": body["as_of"] })
    );
    assert!(body["as_of"].is_string());
}

#[tokio::test]
async fn owner_atlas_reads_an_additive_schema_already_accepted_by_the_daemon() {
    let fixture = Fixture::new();
    let db = fixture.open_db();
    seed_ticket(&db, KEY, "kept", "Invented task before upgrade", None, None);
    let owner = As::Session(sign_in(&db, NOW));

    // Simulate an additive migration left on disk before the older daemon opens it.
    let ahead = SCHEMA_VERSION + 1;
    db.tx::<_, rusqlite::Error>(|conn| {
        conn.execute_batch("ALTER TABLE workspaces ADD COLUMN synthetic_future_note TEXT")?;
        conn.pragma_update(None, "user_version", ahead)
    })
    .unwrap();

    let mut deps = fixture.deps_at(NOW);
    deps.web = Some(Fixture::web());
    assert!(matches!(
        Db::open_read_only(db.path(), &fixture.env),
        Err(overlord_core::Error::Refused { .. })
    ));
    let sibling = deps.db().open_read_only_sibling().unwrap();
    let api = app(deps);
    let reply = send(&api, Method::GET, &scoped(ATLAS, KEY), &owner, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let body = reply.json();
    assert_eq!(body["kind"], "snapshot");
    assert_eq!(
        task(&body, "kept")["safe_title"],
        "Invented task before upgrade"
    );

    let version: i64 = db
        .conn()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, ahead);
    let query_only: bool = sibling
        .conn()
        .pragma_query_value(None, "query_only", |row| row.get(0))
        .unwrap();
    assert!(query_only);
}

#[tokio::test]
async fn only_the_owner_web_session_gets_an_atlas_and_scope_must_be_exact() {
    let w = World::new();
    w.ticket(
        "same",
        "Invented selected task",
        Some("Ann"),
        Some("release"),
    );
    seed_ticket(&w.db, OTHER, "same", TITLE_CANARY, None, None);
    let primary = w.snapshot(KEY).await;
    let other = w.snapshot(OTHER).await;
    assert_eq!(list(&primary, "tasks").len(), 1);
    assert_eq!(task(&primary, "same")["project_key"], "release");
    assert_eq!(task(&other, "same")["safe_title"], TITLE_CANARY);
    assert_ne!(key(&primary, "same"), key(&other, "same"));

    let user = bearer(&mint_user_token(&w.db, "user", T0).unwrap());
    let child = bearer(&mint_session_token(&w.db, KEY, "Ann", T0).unwrap());
    let condition = bearer(&issue_condition_token(&w.db, KEY, T0).unwrap());
    let public = scoped("/api/ticket-states/same", KEY);
    let selected = scoped(ATLAS, KEY);
    for (name, who) in [
        ("bearer", As::Bearer),
        ("user", user),
        ("child", child),
        ("condition", condition),
    ] {
        let allowed = send(&w.app, Method::GET, &public, &who, None).await;
        assert_eq!(
            allowed.status,
            StatusCode::OK,
            "{name} did not authenticate: {}",
            allowed.text
        );
        let refused = send(&w.app, Method::GET, &selected, &who, None).await;
        assert_eq!(
            refused.status,
            StatusCode::FORBIDDEN,
            "{name}: {}",
            refused.text
        );
        assert_eq!(refused.header("cache-control"), Some("private, no-store"));
        assert!(refused.json().get("tasks").is_none());
    }
    let anon = send(&w.app, Method::GET, &selected, &As::Nobody, None).await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anon.header("cache-control"), Some("private, no-store"));

    // The host's web cookie plus a real granted plugin identity is not an owner-web Atlas call.
    let plugin_headers = [(PLUGIN_HEADER, "atlas-fixture")];
    let plugin = send_with(
        &w.app,
        Method::GET,
        &scoped("/api/plugin/v1/workspace", KEY),
        &w.owner,
        None,
        &plugin_headers,
    )
    .await;
    assert_eq!(plugin.status, StatusCode::OK, "{}", plugin.text);
    assert_eq!(plugin.json()["key"], KEY);
    let refused = send_with(
        &w.app,
        Method::GET,
        &selected,
        &w.owner,
        None,
        &plugin_headers,
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    assert_eq!(refused.header("cache-control"), Some("private, no-store"));

    // The sandbox capability opens the actual frame asset, not the usual API authentication gate.
    let frame = send(
        &w.app,
        Method::GET,
        &format!("/plugins/v/{}/fixture.txt", w.frame_cap),
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(frame.status, StatusCode::OK, "{}", frame.text);
    assert_eq!(frame.text, "Invented plugin screen");
    let refused = send(&w.app, Method::GET, &selected, &bearer(&w.frame_cap), None).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);

    let last_accepted = w.get(&scoped(ATLAS, &"🪴".repeat(1024))).await;
    assert_eq!(
        last_accepted.status,
        StatusCode::NOT_FOUND,
        "a 1,024-character scope reaches exact lookup"
    );
    let too_long = scoped(ATLAS, &"🪴".repeat(1025));
    for url in [
        ATLAS,
        "/api/tasks/atlas?project=",
        "/api/tasks/atlas?project=%2Ftest%2Fworkspace%FF",
        "/api/tasks/atlas?project=%2Ftest%2Fworkspace%ZZ",
        "/api/tasks/atlas?project=%2Ftest%00workspace",
        "/api/tasks/atlas?project=%2Ftest%2Fworkspace&project=%2Ftest",
        too_long.as_str(),
    ] {
        let rejected = w.get(url).await;
        assert_eq!(
            rejected.status,
            StatusCode::BAD_REQUEST,
            "{url}: {}",
            rejected.text
        );
        assert_eq!(rejected.header("cache-control"), Some("private, no-store"));
    }
    for missing in [
        "release",
        "/test/WORKSPACE",
        "/test/workspace/",
        " /test/workspace",
        "/test/workspace ",
    ] {
        let reply = w.get(&scoped(ATLAS, missing)).await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{missing}: {}",
            reply.text
        );
        assert_eq!(reply.header("cache-control"), Some("private, no-store"));
        assert!(reply.json().get("tasks").is_none());
    }
    let exact = "/test/atlas � ";
    init_workspace(
        &w.db,
        exact,
        "WhitespaceMain",
        T0,
        &WorkspaceFields::default(),
    )
    .unwrap();
    seed_ticket(&w.db, exact, "a", "Synthetic exact path", None, None);
    assert_eq!(w.snapshot(exact).await["tasks"][0]["slug"], "a");
    let lossy = w
        .get("/api/tasks/atlas?project=%2Ftest%2Fatlas%20%FF%20")
        .await;
    assert_eq!(lossy.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn another_workspaces_oversized_and_unknown_records_cannot_change_the_selected_sample() {
    let w = World::new();
    w.ticket("a", "Invented task A", Some("Ann"), None);
    w.catalog_merge("a");
    let initial = w.snapshot(KEY).await;
    let (_guard, logs) = super::log_support::capture();

    seed_ticket(&w.db, OTHER, "a", TITLE_CANARY, None, None);
    let foreign = raise_card(
        &w.db,
        OTHER,
        "a",
        "probe:imaginary-other-workspace",
        Some(ARG_CANARY),
        None,
        "AnotherMain",
    );
    w.db.conn()
        .execute(
            "UPDATE blockers SET target=?1 WHERE id=?2",
            params![
                format!("{ARG_CANARY}{}", "🪴".repeat(BODY_LIMIT / 4)),
                foreign
            ],
        )
        .unwrap();
    add_many_tasks(&w.db, OTHER, 1000, TITLE_CANARY);

    // The foreign data can exceed its own budget but is not charged to the selected workspace at all.
    assert_over_limit(&w.sample(OTHER).await, OTHER);
    let actual = w.sample(KEY).await;
    assert_eq!(actual.json(), initial); // fixed server clock, so as_of compares too
    for canary in [TITLE_CANARY, ARG_CANARY, PROSE_CANARY] {
        assert!(!actual.text.contains(canary), "{canary} leaked into Atlas");
        assert!(!logs.text().contains(canary), "{canary} leaked into logs");
    }
}

async fn owner_only_and_chain() -> (Value, Value) {
    let w = World::new();
    w.ticket("a", "PR owner", Some("Ann"), None);
    w.ticket("b", "Consumer", Some("Bob"), None);
    w.own_pr("a", None);
    let wait = w.catalog_merge("b");
    let initial = w.snapshot(KEY).await;
    let (source, binding) = binding_for(&initial, wait);
    let a = key(&initial, "a");
    let b = key(&initial, "b");
    assert_eq!(targets(&initial, source), BTreeSet::from([b]));
    assert_eq!(
        list(&initial, "relationships").len(),
        1,
        "ownership joined independent work"
    );
    assert_eq!(
        binding["provenance"],
        json!({
            "owner": { "kind": "task", "workspace": KEY, "id": "a", "display_id": task(&initial, "a")["display_id"] },
            "url": PR,
        })
    );
    let history = w.get(&scoped("/api/tickets/a/history", KEY)).await;
    assert_eq!(history.status, StatusCode::OK, "{}", history.text);

    assert!(blockers::clear(&w.db, KEY, wait, "overlord", "held", T0 + 2.0).unwrap());
    let waits_on_pr = w.catalog_merge("a");
    let chained = task_deps::declare(
        &w.db,
        KEY,
        "b",
        "a",
        "Invented predecessor",
        "Bob",
        T0 + 3.0,
    )
    .unwrap()
    .card_id;
    let current = w.snapshot(KEY).await;
    let (retained, _) = binding_for(&current, waits_on_pr);
    assert_eq!(retained, source);
    assert_eq!(targets(&current, retained), BTreeSet::from([a]));
    assert_eq!(targets(&current, a), BTreeSet::from([b]));
    assert_eq!(list(&current, "relationships").len(), 2);
    assert_eq!(binding_for(&current, chained).1["kind"], "task_dependency");
    (initial, current)
}

#[tokio::test]
async fn an_exact_ticket_watch_and_dependency_share_one_pair_not_one_declaration() {
    let w = World::new();
    w.ticket("a", "Waited-on task", Some("Ann"), None);
    w.ticket("b", "Task with two records", Some("Bob"), None);
    // The actual scheduler parser normalizes the duplicate key by retaining the last entry.
    let watch = w.card(
        "b",
        "probe:ticket-closed",
        r#"{"ticket":"never-present","ticket":"a"}"#,
    );
    let dep = task_deps::declare(&w.db, KEY, "b", "a", "Invented prerequisite", "Bob", T0)
        .unwrap()
        .card_id;
    let malformed = w.card(
        "b",
        "probe:ticket-closed",
        r#"{"ticket":"a","extra":"unproven"}"#,
    );
    let initial = w.snapshot(KEY).await;
    let a = key(&initial, "a");
    let b = key(&initial, "b");
    assert_eq!(list(&initial, "relationships").len(), 1);
    assert_eq!(list(relation(&initial, a, b), "bindings").len(), 2);
    assert_eq!(
        binding_for(&initial, watch).1["kind"],
        "ticket_closed_watch"
    );
    assert_eq!(binding_for(&initial, dep).1["kind"], "task_dependency");
    assert!(
        list(&initial, "annotations")
            .iter()
            .any(|ann| ann["task_key"] == b && ann["reason"] == "unavailable_hold")
    );
    let common = w.get(&scoped("/api/snapshot", KEY)).await;
    assert_eq!(common.status, StatusCode::OK, "{}", common.text);
    let common = common.json();
    for id in [watch, dep, malformed] {
        assert!(
            list(&common, "blockers")
                .iter()
                .any(|row| row["id"] == format!("B{id}"))
        );
    }

    assert!(task_deps::resolve(&w.db, KEY, "b", "a", "user", T0 + 1.0).unwrap());
    let only_watch = w.snapshot(KEY).await;
    assert_eq!(
        only_watch["topology_revision"], initial["topology_revision"],
        "binding removal relaid out a surviving edge"
    );
    assert_eq!(list(relation(&only_watch, a, b), "bindings").len(), 1);
    assert_eq!(binding_for(&only_watch, watch).0, a);

    tickets::close(&w.db, KEY, "a", "user", "invented close", T0 + 2.0).unwrap();
    let closed = w.snapshot(KEY).await;
    assert_eq!(closed["relationships"], json!([]));
    assert!(list(&closed, "annotations").iter().any(|ann| {
        ann["task_key"] == b
            && ann["reason"] == "target_closed_unsettled"
            && ann["read_ref"]
                == json!({"kind": "blocker", "workspace": KEY, "id": format!("B{watch}")})
    }));
    assert!(
        blockers::get(&w.db, KEY, watch)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );

    tickets::remove(&w.db, KEY, "a").unwrap();
    w.ticket("a", "Same slug, new incarnation", None, None);
    assert_ne!(key(&w.snapshot(KEY).await, "a"), a);
}

#[tokio::test]
async fn failed_projection_does_not_replay_a_previous_success() {
    let w = World::new();
    w.ticket("sampled", "Data must not be replayed", None, None);
    assert_eq!(
        task(&w.snapshot(KEY).await, "sampled")["safe_title"],
        "Data must not be replayed"
    );
    w.db.conn().execute("DROP TABLE task_deps", []).unwrap();
    let failed = w.get(&scoped(ATLAS, KEY)).await;
    assert_eq!(
        failed.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        failed.text
    );
    assert_eq!(failed.header("cache-control"), Some("private, no-store"));
    assert!(failed.json()["error"].is_string());
    assert_eq!(failed.json().as_object().unwrap().len(), 1);
    assert!(!failed.text.contains("Data must not be replayed"));
}

#[tokio::test]
async fn a_pull_transfer_changes_reader_refs_but_not_which_tasks_the_waits_hold() {
    use super::slot_support::{ReadySlot, ready_slot};

    let w = World::new();
    w.ticket("former", "Invented former PR owner", Some("Ann"), None);
    w.ticket("new", "Invented new PR owner", Some("Bob"), None);
    w.ticket("consumer", "Invented downstream work", None, None);
    let first_slot = ReadySlot {
        repo: "atlas-example/imaginary",
        base: "main",
        pr: 42,
        slug: "former",
        session: "Ann",
        head: BRANCH_HEAD,
    };
    let slot = ready_slot(&w.db, KEY, &first_slot, T0).slot_no;
    let link = task_links::link_of_slot(&w.db, KEY, slot).unwrap().unwrap();
    let native = w.card_with("former", "pr-merged", Some(PR), None, "overlord");
    let catalog = w.catalog_merge("consumer");
    let outside = w.card("consumer", "outside-pr-merged", PR);
    let dependency = task_deps::declare(
        &w.db,
        KEY,
        "consumer",
        "former",
        "Invented prerequisite",
        "user",
        T0,
    )
    .unwrap()
    .card_id;

    let before = w.snapshot(KEY).await;
    crate::merge::slots::cancel(&w.db, KEY, slot, None, T0 + 1.0).unwrap();
    ready_slot(
        &w.db,
        KEY,
        &ReadySlot {
            slug: "new",
            session: "Bob",
            ..first_slot
        },
        T0 + 2.0,
    );
    let after = w.snapshot(KEY).await;

    let waits = [
        (native, "pr_merged", "former"),
        (catalog, "catalog_pr_merged", "consumer"),
        (outside, "outside_pr_merged", "consumer"),
    ];
    for (sample, owner) in [(&before, "former"), (&after, "new")] {
        let display_id = &task(sample, owner)["display_id"];
        let mut sources = BTreeSet::new();
        for (id, case, waiter) in waits {
            let (source, binding) = binding_for(sample, id);
            assert!(sources.insert(source), "{case} shared a blockage");
            assert_eq!(blockage(sample, source)["case"], case);
            assert_eq!(binding["condition"]["target"], PR);
            assert_eq!(
                targets(sample, source),
                BTreeSet::from([key(sample, waiter)])
            );
            if id == native && owner == "new" {
                assert!(binding.get("provenance").is_none());
                assert!(binding.get("ci_refs").is_none());
            } else {
                assert_eq!(
                    binding["provenance"],
                    json!({
                        "owner": { "kind": "task", "workspace": KEY, "id": owner, "display_id": display_id },
                        "url": PR,
                    })
                );
                assert_eq!(
                    binding["ci_refs"],
                    json!([{
                        "owner_display_id": display_id, "link_id": link, "phase": "branch", "sha": BRANCH_HEAD,
                    }])
                );
            }
        }
        let former = key(sample, "former");
        assert_eq!(binding_for(sample, dependency).0, former);
        assert_eq!(
            targets(sample, former),
            BTreeSet::from([key(sample, "consumer")])
        );
        assert!(targets(sample, key(sample, "new")).is_empty());
        assert_eq!(list(sample, "relationships").len(), 4);
    }
    assert_eq!(before["topology_revision"], after["topology_revision"]);
    assert_eq!(
        binding_for(&before, native).0,
        binding_for(&after, native).0
    );
}

#[tokio::test]
async fn a_store_valid_empty_slug_has_no_pr_owner_navigation() {
    let w = World::new();
    w.ticket("", "Invented owner without a navigable slug", None, None);
    w.ticket("consumer", "Invented external waiter", None, None);
    w.own_pr("", None);
    let wait = w.catalog_merge("consumer");

    let sample = w.snapshot(KEY).await;
    assert_eq!(
        task(&sample, "")["safe_title"],
        "Invented owner without a navigable slug"
    );
    let (source, binding) = binding_for(&sample, wait);
    assert_eq!(
        targets(&sample, source),
        BTreeSet::from([key(&sample, "consumer")])
    );
    assert_eq!(binding["condition"]["target"], PR);
    assert!(binding.get("provenance").is_none());
    assert!(binding.get("ci_refs").is_none());
}

#[tokio::test]
async fn distinct_merge_check_release_slack_and_unknown_records_never_share_by_label() {
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const REPLACEMENT: &str = "2222222222222222222222222222222222222222";
    let w = World::new();
    w.ticket("a", "Invented PR owner", Some("Ann"), None);
    w.ticket("b", "Invented external waiter", Some("Bob"), None);

    w.db.conn().execute(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
             state, ordered_ts, updated_ts) VALUES (?1, 21, 'atlas-example/imaginary', 'main', 'a', 'Ann', 42, ?2, 'ready', ?3, ?3)",
        params![KEY, HEAD, T0],
    ).unwrap();
    w.own_pr("a", Some(21));
    let native = w.card_with("a", "pr-merged", None, None, "Ann");
    let catalog = w.catalog_merge("b");
    let mixed_url = "https://github.com/Atlas-Example/Imaginary/pull/42";
    let mixed = w.card(
        "a",
        "probe:pr-merged",
        &json!({"pr": mixed_url}).to_string(),
    );
    let owner_scoped = w.catalog_merge("a");
    w.db.conn()
        .execute(
            "UPDATE blockers SET owner='user' WHERE id=?1",
            [owner_scoped],
        )
        .unwrap();
    let pinned = w.card_with(
        "a",
        "pr-checks-done",
        Some(PR),
        Some(&format!("21:{HEAD}")),
        "overlord",
    );
    let tag = w.card(
        "b",
        "probe:release-tag-exists",
        r#"{"repo":"atlas-example/imaginary","tag":"v0.0.42"}"#,
    );
    let slack_record = |after: i64| {
        json!({
        "target": {"team": "TATLAS", "channel": "CATLAS", "sender": "UATLAS", "after": after, "thread": 1_799_998_999_000_000_i64},
        "app": "AATLAS",
        "identity": {"team": "TATLAS", "user": "UATLASBOT", "bot": true},
        "kind": "channel",
    }).to_string()
    };
    let slack_one = w.card("a", "slack-reply", &slack_record(1_799_999_000_000_001));
    let slack_two = w.card("b", "slack-reply", &slack_record(1_799_999_000_000_002));
    blockers::put_probe(
        &w.db,
        KEY,
        &blockers::NewProbe {
            name: "imaginary-custom-script",
            title: "Synthetic approved watch candidate",
            description: "An invented condition held for review.",
            script: "#!/usr/bin/env python3\nraise SystemExit(1)\n",
            params: &["pr".to_owned(), "secret".to_owned()],
        },
        "Ann",
        T0,
    )
    .unwrap();
    let custom_field = format!(r#"{{"pr":"{PR}","secret":"{ARG_CANARY}"}}"#);
    let custom_a = w.card("a", "probe:imaginary-custom-script", &custom_field);
    let custom_b = w.card("b", "probe:imaginary-custom-script", &custom_field);
    w.card("b", "imaginary-unsupported-native", ARG_CANARY);

    let first = w.snapshot(KEY).await;
    let mut keys = BTreeSet::new();
    for (id, case) in [
        (native, "pr_merged"),
        (catalog, "catalog_pr_merged"),
        (mixed, "catalog_pr_merged"),
        (owner_scoped, "catalog_pr_merged"),
        (pinned, "pr_checks_done"),
        (tag, "release_tag"),
        (slack_one, "slack_reply"),
        (slack_two, "slack_reply"),
        (custom_a, "probe"),
        (custom_b, "probe"),
    ] {
        let (source, binding) = binding_for(&first, id);
        assert!(keys.insert(source), "B{id} improperly shares a condition");
        assert_eq!(blockage(&first, source)["case"], case);
        assert_eq!(binding["condition"]["case"], case);
    }
    assert_eq!(binding_for(&first, pinned).1["condition"]["head"], HEAD);
    assert_eq!(
        binding_for(&first, mixed).1["condition"]["target"],
        mixed_url
    );
    assert_eq!(binding_for(&first, mixed).1["provenance"]["url"], PR);
    for id in [custom_a, custom_b] {
        assert_eq!(binding_for(&first, id).1["phase"], "pending_review");
    }
    assert_eq!(first["coverage"], "partial");
    assert!(
        list(&first, "annotations")
            .iter()
            .any(|a| a["task_key"] == key(&first, "b") && a["reason"] == "unavailable_hold")
    );
    for canary in [PROSE_CANARY, ARG_CANARY, "TATLAS", "CATLAS", "UATLAS"] {
        assert!(!first.to_string().contains(canary), "leaked {canary}");
    }

    w.db.conn()
        .execute(
            "UPDATE merge_slot SET head_sha=?1 WHERE workspace=?2 AND slot_no=21",
            (REPLACEMENT, KEY),
        )
        .unwrap();
    let changed = w.snapshot(KEY).await;
    let pinned_source = binding_for(&first, pinned).0;
    assert!(
        !list(&changed, "blockages")
            .iter()
            .any(|b| b["blockage_key"] == pinned_source)
    );
    for id in [
        native,
        catalog,
        mixed,
        owner_scoped,
        tag,
        slack_one,
        slack_two,
    ] {
        assert_eq!(binding_for(&first, id).0, binding_for(&changed, id).0);
    }
    assert!(
        blockers::get(&w.db, KEY, pinned)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );
}

#[tokio::test]
async fn another_tasks_slot_cannot_change_attached_ci_coverage() {
    let w = World::new();
    w.ticket("owner", "Unrelated slot owner", Some("Ann"), None);
    w.ticket("waiter", "Invented waiter", Some("Bob"), None);
    w.db.conn().execute(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
             state, ordered_ts, updated_ts) VALUES (?1, 21, 'atlas-example/imaginary', 'main', 'owner', 'Ann', 42, ?2, 'ready', ?3, ?3)",
        (KEY, BRANCH_HEAD, T0),
    ).unwrap();
    w.own_pr("owner", Some(21));
    w.card_with(
        "waiter",
        "pr-checks-done",
        Some(PR),
        Some(&format!("21:{BRANCH_HEAD}")),
        "overlord",
    );

    let baseline = w.snapshot(KEY).await;
    assert_eq!(baseline["coverage"], "partial");
    assert_eq!(baseline["blockages"], json!([]));
    let [annotation] = list(&baseline, "annotations") else {
        panic!("expected one opaque hold: {baseline}");
    };
    assert_eq!(annotation["task_key"], key(&baseline, "waiter"));
    assert_eq!(annotation["reason"], "unavailable_hold");
    assert!(annotation.get("read_ref").is_none());

    for (sql, head) in [
        (
            "UPDATE merge_slot SET head_sha=?2 WHERE workspace=?1 AND slot_no=21",
            Some(MAIN_HEAD),
        ),
        (
            "UPDATE merge_slot SET state='cancelled', head_sha=?2 WHERE workspace=?1 AND slot_no=21",
            Some(BRANCH_HEAD),
        ),
        (
            "UPDATE merge_slot SET state='ready' WHERE workspace=?1 AND slot_no=21",
            None,
        ),
        // Claiming another task's slot locally does not make it the waiter's.
        (
            "UPDATE task_links SET slug='waiter' WHERE workspace=?1 AND slot_no=21",
            None,
        ),
        // A stale local repo/PR still cannot prove ownership, even when both slugs match.
        (
            "UPDATE task_links SET repo='atlas-example/stale', pr=43 WHERE workspace=?1 AND slot_no=21",
            None,
        ),
        (
            "UPDATE merge_slot SET slug='waiter' WHERE workspace=?1 AND slot_no=21",
            None,
        ),
    ] {
        let args = rusqlite::params_from_iter(std::iter::once(KEY).chain(head));
        assert_eq!(w.db.conn().execute(sql, args).unwrap(), 1);
        let sample = w.snapshot(KEY).await;
        for field in ["coverage", "blockages", "annotations"] {
            assert_eq!(sample[field], baseline[field], "{field} after {sql}");
        }
    }
}

fn question(id: &str) -> Question {
    Question {
        id: id.into(),
        title: "Synthetic question content not for Atlas".into(),
        context: vec![PROSE_CANARY.into()],
        recommendation: None,
        kind: QuestionKind::Go {
            sets_going: "Invented plan".into(),
            reversal: "Invented reversal".into(),
        },
    }
}

fn question_sources(value: &Value) -> BTreeSet<&str> {
    list(value, "blockages")
        .iter()
        .filter(|b| b["case"] == "question")
        .map(|b| b["blockage_key"].as_str().unwrap())
        .collect()
}

fn question_binding(value: &Value, id: i64) -> (&str, &Value) {
    let want = json!({"kind": "question", "workspace": KEY, "id": id});
    list(value, "relationships")
        .iter()
        .find_map(|r| {
            list(r, "bindings")
                .iter()
                .find(|b| b["read_ref"] == want)
                .map(|b| (r["prerequisite"].as_str().unwrap(), b))
        })
        .unwrap_or_else(|| panic!("missing exact question reader Q{id}"))
}

#[tokio::test]
async fn linked_question_uses_the_same_identity_during_dispatch_without_an_open_reader_action() {
    let w = World::new();
    w.ticket("a", "Exact question waiter", Some("Ann"), None);
    let ordinary =
        asks::raise_question(&w.db, KEY, "Ann", &question("ordinary"), None, T0).unwrap();
    let mut revised = question("linked");
    let original =
        asks::raise_handoff_question(&w.db, KEY, "Lead", &revised, None, "a", T0).unwrap();
    revised.title.push_str(" (revised)");
    let latest =
        asks::raise_handoff_question(&w.db, KEY, "Lead", &revised, None, "a", T0 + 1.0).unwrap();
    let parallel = asks::raise_handoff_question(
        &w.db,
        KEY,
        "Lead",
        &question("parallel"),
        None,
        "a",
        T0 + 2.0,
    )
    .unwrap();
    assert_ne!(original, latest);

    let waiting = w.snapshot(KEY).await;
    let waiter = key(&waiting, "a");
    let (active, pending) = question_binding(&waiting, latest);
    let parallel_key = question_binding(&waiting, parallel).0;
    assert_eq!(
        question_sources(&waiting),
        BTreeSet::from([active, parallel_key])
    );
    assert_eq!(targets(&waiting, active), BTreeSet::from([waiter]));
    assert_eq!(pending["phase"], "pending_answer");
    assert!(!waiting.to_string().contains(revised.title.as_str()));
    assert!(!waiting.to_string().contains(PROSE_CANARY));

    let reply = w.get(&scoped("/api/snapshot", KEY)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let reader = reply.json();
    let exact = list(&reader, "asks")
        .iter()
        .map(|a| a["id"].as_i64().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(exact, BTreeSet::from([latest, parallel, ordinary]));
    let calls = w.fixture.rpc.calls();

    let observed = asks::ask_of(&w.db, latest).unwrap().unwrap();
    assert_eq!(
        asks::claim_user_answer(
            &w.db,
            &observed,
            AskState::Answered,
            Some(ARG_CANARY),
            "user",
            T0 + 3.0
        )
        .unwrap(),
        Some(true)
    );
    let dispatch = w.snapshot(KEY).await;
    assert_eq!(
        question_sources(&dispatch),
        BTreeSet::from([active, parallel_key])
    );
    let dispatch_binding = &list(relation(&dispatch, active, waiter), "bindings")[0];
    assert_eq!(dispatch_binding["binding_key"], pending["binding_key"]);
    assert_eq!(dispatch_binding["phase"], "dispatching");
    assert!(dispatch_binding.get("read_ref").is_none());
    assert_eq!(dispatch["topology_revision"], waiting["topology_revision"]);
    assert!(!dispatch.to_string().contains(ARG_CANARY));

    asks::reopen_ask(&w.db, latest, T0 + 4.0).unwrap();
    assert_eq!(question_binding(&w.snapshot(KEY).await, latest).0, active);
    tickets::assign(&w.db, KEY, "a", "Bob", T0 + 5.0).unwrap();
    let transferred = w.snapshot(KEY).await;
    assert_eq!(key(&transferred, "a"), waiter);
    assert_eq!(question_binding(&transferred, latest).0, active);
    assert_eq!(w.fixture.rpc.calls(), calls, "the Atlas read sent work");
}

#[tokio::test]
async fn a_question_without_an_exact_js_reader_ref_still_holds_its_waiter() {
    const MAX: i64 = 9_007_199_254_740_991;
    let w = World::new();
    w.ticket("a", "Exact question waiter", Some("Ann"), None);
    for (name, id) in [("representable", MAX), ("unrepresentable", MAX + 1)] {
        let saved =
            asks::raise_handoff_question(&w.db, KEY, "Lead", &question(name), None, "a", T0)
                .unwrap();
        w.db.conn()
            .execute("UPDATE asks SET id=?2 WHERE id=?1", (saved, id))
            .unwrap();
    }
    let sample = w.snapshot(KEY).await;
    assert_eq!(question_sources(&sample).len(), 2);
    assert_eq!(question_binding(&sample, MAX).1["phase"], "pending_answer");
    assert!(
        list(&sample, "relationships")
            .iter()
            .flat_map(|pair| list(pair, "bindings"))
            .any(|binding| {
                binding["phase"] == "pending_answer" && binding.get("read_ref").is_none()
            })
    );
}

#[tokio::test]
async fn a_main_failure_receipt_requires_its_exact_outstanding_alert() {
    let w = World::new();
    w.ticket("a", "Exact question waiter", Some("Ann"), None);
    let id = asks::raise_handoff_question(&w.db, KEY, "Lead", &question("failure"), None, "a", T0)
        .unwrap();
    let ask = asks::ask_of(&w.db, id).unwrap().unwrap();
    assert_eq!(
        asks::claim_user_answer(&w.db, &ask, AskState::Answered, None, "user", T0 + 1.0).unwrap(),
        Some(true)
    );
    w.db.conn()
        .execute(
            "UPDATE asks SET answered_ts=?2, handoff_sent_ts=?2 WHERE id=?1",
            (id, T0 + 2.0),
        )
        .unwrap();
    assert_eq!(w.snapshot(KEY).await["annotations"], json!([]));
    blockers::sync_handoff_wake_failures(&w.db, KEY, T0 + 2.0).unwrap();
    let failed = w.snapshot(KEY).await;
    assert_eq!(failed["annotations"][0]["delivery"], "unconfirmed");
    assert_eq!(failed["annotations"][0]["outcome"], "answered");
    assert_eq!(failed["relationships"], json!([]));
    let alert = blockers::open_of(&w.db, KEY, "a")
        .unwrap()
        .into_iter()
        .find(|card| card.name == "handoff-wake-unconfirmed")
        .unwrap();
    assert!(blockers::clear(&w.db, KEY, alert.id, "user", "cleared", T0 + 3.0).unwrap());
    assert_eq!(w.snapshot(KEY).await["annotations"], json!([]));
}

#[tokio::test]
async fn delivery_reports_a_long_manual_reason_as_typed_cleared_only() {
    let w = World::new();
    w.ticket("waiter", "Invented waiter", Some("Ann"), None);
    let id = w.card("waiter", "local-jobs-done", "invented worker");
    let reason = format!("cleared: {}", PROSE_CANARY.repeat(1024));
    assert!(blockers::clear(&w.db, KEY, id, "user", &reason, T0 + 1.0).unwrap());
    w.db.conn().execute(
        "INSERT INTO task_link_wakes (card_id,workspace,slug,incarnation,epoch,session,state,terminal_ts)
         SELECT ?2,s.workspace,s.slug,a.incarnation,a.epoch,s.session,'accepted',?3
           FROM subjects s JOIN ticket_assignments a USING (workspace,slug)
          WHERE s.workspace=?1 AND s.slug='waiter'",
        (KEY, id, T0 + 2.0),
    ).unwrap();

    let reply = w.sample(KEY).await;
    let sample = reply.json();
    let [delivery] = list(&sample, "annotations") else {
        panic!("expected one delivery receipt: {sample}");
    };
    assert_eq!(delivery["task_key"], key(&sample, "waiter"));
    assert_eq!(delivery["delivery"], "accepted");
    assert_eq!(delivery["outcome"], "cleared");
    assert!(!reply.text.contains(PROSE_CANARY));
    for malformed in ["Cleared: reason", "cleared:reason"] {
        w.db.conn()
            .execute(
                "UPDATE blockers SET outcome=?2 WHERE id=?1",
                (id, malformed),
            )
            .unwrap();
        let sample = w.snapshot(KEY).await;
        assert_eq!(sample["annotations"][0]["delivery"], "accepted");
        assert!(sample["annotations"][0]["outcome"].is_null());
        assert!(!sample.to_string().contains(malformed));
    }
}

#[tokio::test]
async fn an_unfenced_ticket_watch_receipt_stays_hidden_after_backdated_slug_reuse() {
    let w = World::new();
    w.ticket("waiter", "Invented waiter", Some("Ann"), None);
    w.ticket("target", "Original prerequisite", None, None);
    let raised = T0 + 2.0;
    let cleared = T0 + 6.0;
    let (id, _) = blockers::raise(
        &w.db,
        KEY,
        &NewBlocker {
            slug: "waiter",
            kind: BlockerKind::Wait,
            name: "probe:ticket-closed",
            target: Some(r#"{"ticket":"target"}"#),
            prose: PROSE_CANARY,
            detail: None,
            owner: None,
            raised_by: "Ann",
            next_ts: Some(T0 + 3.0),
            every_s: Some(30.0),
        },
        raised,
    )
    .unwrap();
    let open = w.snapshot(KEY).await;
    let (target, binding) = binding_for(&open, id);
    assert_eq!(target, key(&open, "target"));
    assert_eq!(binding["kind"], "ticket_closed_watch");
    assert_eq!(binding["phase"], "watching");

    tickets::close(&w.db, KEY, "target", "user", "invented close", T0 + 4.0).unwrap();
    let closed = w.snapshot(KEY).await;
    assert_eq!(closed["relationships"], json!([]));
    let [unsettled] = list(&closed, "annotations") else {
        panic!("expected the unresolved watch boundary: {closed}");
    };
    assert_eq!(unsettled["reason"], "target_closed_unsettled");
    assert_eq!(unsettled["read_ref"]["id"], format!("B{id}"));

    assert!(blockers::clear(&w.db, KEY, id, "overlord", "held", cleared).unwrap());
    w.db.conn()
        .execute(
            "INSERT INTO task_link_wakes (card_id,workspace,slug,incarnation,epoch,session,state,terminal_ts)
             SELECT ?2,s.workspace,s.slug,a.incarnation,a.epoch,s.session,'unconfirmed',?3
               FROM subjects s JOIN ticket_assignments a USING (workspace,slug)
              WHERE s.workspace=?1 AND s.slug='waiter'",
            (KEY, id, T0 + 7.0),
        )
        .unwrap();
    blockers::sync_wait_wake_failures(&w.db, KEY, T0 + 8.0).unwrap();

    let settled = w.snapshot(KEY).await;
    assert_eq!(settled["relationships"], json!([]));
    assert_eq!(settled["annotations"], json!([]));

    seed_ticket(&w.db, OTHER, "target", "Different workspace", None, None);
    tickets::close(&w.db, OTHER, "target", "user", "invented close", T0 + 4.0).unwrap();
    tickets::remove(&w.db, KEY, "target").unwrap();
    assert_eq!(w.snapshot(KEY).await["annotations"], json!([]));

    // The replacement is actually created after deletion, but a clock rollback places
    // both timestamps inside the old reader's apparent proof: created < raised < closed < cleared.
    tickets::add(
        &w.db,
        KEY,
        &NewTicket {
            slug: "target",
            title: "Replacement prerequisite",
            ..NewTicket::default()
        },
        T0 + 1.0,
    )
    .unwrap();
    assert_eq!(w.snapshot(KEY).await["annotations"], json!([]));
    tickets::close(&w.db, KEY, "target", "user", "invented close", T0 + 5.0).unwrap();
    let replaced = w.snapshot(KEY).await;
    assert_eq!(replaced["annotations"], json!([]));
    assert_eq!(replaced["relationships"], json!([]));
}

#[tokio::test]
async fn a_rejected_condition_receipt_exposes_the_typed_outcome_not_the_review_reasons() {
    let w = World::new();
    w.ticket("waiter", "Invented waiter", Some("Ann"), None);
    let id = w.card("waiter", "probe:invented-custom-condition", "{}");
    assert!(blockers::clear(&w.db, KEY, id, "overlord", "rejected", T0 + 1.0).unwrap());
    w.db.conn()
        .execute(
            "INSERT INTO task_link_wakes (card_id,workspace,slug,incarnation,epoch,session,state,deadline,text)
             SELECT ?2,s.workspace,s.slug,a.incarnation,a.epoch,s.session,'pending',?3,?4
               FROM subjects s JOIN ticket_assignments a USING (workspace,slug)
              WHERE s.workspace=?1 AND s.slug='waiter'",
            (KEY, id, NOW + 30.0, format!("Main rejected the condition: {PROSE_CANARY}")),
        )
        .unwrap();

    let reply = w.sample(KEY).await;
    let sample = reply.json();
    let [receipt] = list(&sample, "annotations") else {
        panic!("expected a rejection receipt: {sample}");
    };
    assert_eq!(receipt["task_key"], key(&sample, "waiter"));
    assert_eq!(receipt["delivery"], "pending");
    assert_eq!(receipt["outcome"], "rejected");
    assert!(!reply.text.contains(PROSE_CANARY));
    w.db.conn()
        .execute(
            "UPDATE task_link_wakes SET state='claimed' WHERE card_id=?1",
            [id],
        )
        .unwrap();
    assert_eq!(
        w.snapshot(KEY).await["annotations"][0]["delivery"],
        "pending"
    );

    for (active, deadline, terminal) in [
        ("pending", NOW, "expired"),
        ("claimed", NOW - 1.0, "unconfirmed"),
    ] {
        w.db.conn()
            .execute(
                "UPDATE task_link_wakes SET state=?2, deadline=?3, terminal_ts=NULL, text=?4
                   WHERE card_id=?1",
                (id, active, deadline, PROSE_CANARY),
            )
            .unwrap();
        assert_eq!(
            w.snapshot(KEY).await["annotations"],
            json!([]),
            "{active} past its lease must not report delivery or synthesize a terminal state"
        );

        w.db.conn()
            .execute(
                "UPDATE task_link_wakes SET state=?2, deadline=NULL, terminal_ts=?3, text=NULL
                   WHERE card_id=?1",
                (id, terminal, NOW),
            )
            .unwrap();
        blockers::sync_wait_wake_failures(&w.db, KEY, NOW).unwrap();
        let recorded = w.snapshot(KEY).await;
        let [receipt] = list(&recorded, "annotations") else {
            panic!("expected the writer's recorded terminal receipt: {recorded}");
        };
        assert_eq!(receipt["delivery"], terminal);
        assert_eq!(receipt["outcome"], "rejected");
        assert_eq!(
            receipt["settled_at"],
            json!(overlord_core::time::iso(Some(T0 + 1.0)))
        );
    }
}

// Store writers used above are deliberately not called thousands of times. The cap cases need many real, distinct
// fixture rows, not their write-path history. The SQLite subject trigger still assigns real incarnation identities.
fn add_many_tasks(db: &Db, workspace: &str, count: i64, title: &str) {
    db.conn()
        .execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?2)
         INSERT INTO subjects (workspace, slug, title, created_ts)
         SELECT ?1, printf('mass-%04d', i), ?3, ?4 FROM n",
            params![workspace, count, title, T0],
        )
        .unwrap();
}

fn fill_dependency_rows(db: &Db, workspace: &str, count: i64) {
    db.conn().execute(
        "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id)
         SELECT ?1, waiter.slug, earlier.slug, 'Synthetic release gate', 'Ann', ?3,
                100000 + row_number() OVER (ORDER BY waiter.slug, earlier.slug)
           FROM subjects waiter JOIN subjects earlier ON earlier.workspace=waiter.workspace AND earlier.slug<waiter.slug
          WHERE waiter.workspace=?1 ORDER BY waiter.slug, earlier.slug LIMIT ?2",
        params![workspace, count, T0],
    ).unwrap();
}

fn retain_dependencies(db: &Db, workspace: &str, count: usize) {
    let end = 100_000 + i64::try_from(count).unwrap();
    db.conn()
        .execute(
            "UPDATE task_deps SET resolved_ts=CASE WHEN card_id>?2 THEN ?3 END WHERE workspace=?1",
            params![workspace, end, T0],
        )
        .unwrap();
}

#[tokio::test]
async fn exact_task_and_auxiliary_caps_allow_the_boundary_but_refuse_the_next_entry() {
    let task_world = World::new();
    add_many_tasks(&task_world.db, KEY, 1000, "Invented task cap");
    assert_eq!(list(&task_world.snapshot(KEY).await, "tasks").len(), 1000);
    task_world.ticket("last", "Invented overflow", None, None);
    assert_over_limit(&task_world.sample(KEY).await, KEY);

    let aux_world = World::new();
    add_many_tasks(&aux_world.db, KEY, 96, "Invented auxiliary cap");
    fill_dependency_rows(&aux_world.db, KEY, 4001);
    retain_dependencies(&aux_world.db, KEY, 4000);
    let at = aux_world.snapshot(KEY).await;
    assert_eq!(
        list(&at, "relationships")
            .iter()
            .map(|r| list(r, "bindings").len())
            .sum::<usize>(),
        4000
    );
    retain_dependencies(&aux_world.db, KEY, 4001);
    assert_over_limit(&aux_world.sample(KEY).await, KEY);
}

#[tokio::test]
async fn actual_escaped_utf8_at_two_mib_is_accepted_and_one_extra_byte_is_refused() {
    let w = World::new();
    // The ref carries its exact workspace each time, so hit the byte cap well before either row cap.
    let workspace = format!("/{}", "x".repeat(1023));
    init_workspace(
        &w.db,
        &workspace,
        "ByteMain",
        T0,
        &WorkspaceFields::default(),
    )
    .unwrap();
    add_many_tasks(&w.db, &workspace, 96, "");
    fill_dependency_rows(&w.db, &workspace, 4000);
    retain_dependencies(&w.db, &workspace, 1);
    let first = w.sample(&workspace).await;
    retain_dependencies(&w.db, &workspace, 2);
    let second = w.sample(&workspace).await;
    let bytes_per_pair = second.text.len() - first.text.len();
    let count = 2 + (BODY_LIMIT - second.text.len()) / bytes_per_pair;
    assert!(
        (3..4000).contains(&count),
        "fixture needs to hit the byte limit before the entry limit"
    );
    retain_dependencies(&w.db, &workspace, count);
    let short = w.sample(&workspace).await;
    let mut padding = BODY_LIMIT - short.text.len();
    // Spread over distinct titles to stay within the permitted display-text length. Escaping and UTF-8 both
    // cost bytes; measuring chars or raw lengths would allow the following one-byte-overflow response.
    let mut last_title = None;
    for i in 1..=96 {
        if padding == 0 {
            break;
        }
        let slug = format!("mass-{i:04}");
        let bytes = padding.min(256);
        let title = format!("{}{}", "🪴\"".repeat(bytes / 6), "x".repeat(bytes % 6));
        w.db.conn()
            .execute(
                "UPDATE subjects SET title=?1 WHERE workspace=?2 AND slug=?3",
                params![title, workspace, slug],
            )
            .unwrap();
        last_title = Some(slug);
        padding -= bytes;
    }
    assert_eq!(padding, 0);
    let at = w.sample(&workspace).await;
    assert_eq!(at.text.len(), BODY_LIMIT);
    let at_body = at.json();
    assert_eq!(at_body["kind"], "snapshot");
    assert_eq!(list(&at_body, "relationships").len(), count);
    let slug = last_title.unwrap_or_else(|| "mass-0001".into());
    w.db.conn()
        .execute(
            "UPDATE subjects SET title=title||'x' WHERE workspace=?1 AND slug=?2",
            params![workspace, slug],
        )
        .unwrap();
    assert_over_limit(&w.sample(&workspace).await, &workspace);
}

fn check(state: CheckState, name: &str) -> CheckRead {
    CheckRead {
        check: CiCheck {
            name: name.into(),
            url: String::new(),
        },
        state,
        queued: false,
        started: Some(T0 + 1.0),
        finished: (state == CheckState::Pass).then_some(T0 + 18.0),
    }
}

async fn owner_check_reader(w: &World) -> Value {
    // Capture only the authorized owner link sample, not the unrelated sections of the broad reader.
    let answer = w.get(&scoped("/api/snapshot", KEY)).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let sample = answer.json();
    let owner = list(&sample["table"], "subjects")
        .iter()
        .find(|t| t["slug"] == "a")
        .unwrap();
    json!({
        "workspace": sample["table"]["workspace"]["key"],
        "id": owner["id"],
        "slug": owner["slug"],
        "closed": owner["closed"],
        "links": owner["links"],
    })
}

#[tokio::test]
async fn the_owner_reader_never_captures_orphan_branch_checks_before_the_new_links_first_poll() {
    const MIRROR: &str = "https://github.com/atlas-example/mirror/pull/42";
    let w = World::new();
    w.ticket("old", "Invented prior owner", None, None);
    w.own_pr("old", None);
    let link = task_links::link_of_pr(&w.db, KEY, "atlas-example/imaginary", 42, Some(702))
        .unwrap()
        .unwrap();
    let failed = check(CheckState::Fail, "Synthetic prior repository");
    task_link_checks::record(&w.db, KEY, link, BRANCH_HEAD, &[failed], T0).unwrap();
    tickets::remove(&w.db, KEY, "old").unwrap();
    assert!(
        task_link_checks::checks_of(&w.db, KEY, link)
            .unwrap()
            .is_some()
    );

    w.ticket("a", "Invented replacement owner", None, None);
    w.ticket("b", "Invented dependent", None, None);
    task_links::upsert(
        &w.db,
        KEY,
        &task_links::Row {
            slug: "a",
            repo: "atlas-example/mirror",
            pr: 42,
            state: PrState::Open,
            head: "feat/mirror",
            how: How::Branch,
            slot_no: None,
            repo_id: Some(703),
        },
        T0,
    )
    .unwrap();
    assert_eq!(
        task_links::link_of_pr(&w.db, KEY, "atlas-example/mirror", 42, Some(703)).unwrap(),
        Some(link)
    );
    let wait = w.card("b", "probe:pr-merged", &json!({"pr": MIRROR}).to_string());
    let captured = owner_check_reader(&w).await;
    assert_eq!(captured["links"][0]["url"], MIRROR);
    assert_eq!(captured["links"][0]["checks"]["head"], Value::Null);
    assert_eq!(captured["links"][0]["checks"]["fail"], json!([]));

    task_link_checks::record(
        &w.db,
        KEY,
        link,
        BRANCH_HEAD,
        &[check(CheckState::Pending, "Synthetic mirror check")],
        NOW,
    )
    .unwrap();
    let atlas = w.snapshot(KEY).await;
    let refs = &binding_for(&atlas, wait).1["ci_refs"];
    assert_eq!(refs[0]["phase"], "branch");
    assert_eq!(refs[0]["link_id"], link);
    assert_eq!(refs[0]["sha"], BRANCH_HEAD);
    assert_eq!(refs[0]["owner_display_id"], captured["id"]);
    let fresh = owner_check_reader(&w).await;
    assert_eq!(fresh["links"][0]["checks"]["head"], BRANCH_HEAD);
    assert_eq!(fresh["links"][0]["checks"]["pending"], 1);
}

#[tokio::test]
async fn rule_warnings_keep_receipt_like_names_without_fabricating_deliveries() {
    let w = World::new();
    w.ticket("a", "Invented rule owner", None, None);
    w.db.conn().execute(
        "INSERT INTO blockers (id,workspace,slug,kind,name,prose,raised_by,raised_ts)
         VALUES (1,?1,'a','rule','wait-wake-failed','Synthetic rule one','user',?2),
                (2,?1,'a','rule','handoff-wake-unconfirmed','Synthetic rule two','user',?2),
                (3,?1,'a','broken-infra','wait-wake-failed','Synthetic derived failure','overlord',?2),
                (4,?1,'a','broken-infra','handoff-wake-unconfirmed','Synthetic derived handoff','overlord',?2)",
        (KEY, T0),
    ).unwrap();
    let value = w.snapshot(KEY).await;
    assert_eq!(value["coverage"], "complete");
    let annotations = list(&value, "annotations");
    assert_eq!(annotations.len(), 2);
    let ids = annotations
        .iter()
        .map(|one| {
            assert_eq!(one["reason"], "warning");
            one["read_ref"]["id"].as_str().unwrap()
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(ids, BTreeSet::from(["B1", "B2"]));
}

fn domain_rows(db: &Db) -> String {
    db.conn().query_row(
        "SELECT json_array(
            (SELECT json_group_array(json_array(slug, closed_ts, pending_brief)) FROM subjects),
            (SELECT json_group_array(json_array(id, target, detail, cleared_ts, outcome, next_ts, checks)) FROM blockers),
            (SELECT json_group_array(json_array(card_id, resolved_ts, outcome, woken_ts)) FROM task_deps),
            (SELECT json_group_array(json_array(id, kind, ts, data)) FROM ticket_history),
            (SELECT json_group_array(json_array(card_id, state, terminal_ts)) FROM task_link_wakes),
            (SELECT json_group_array(json_array(id, state, answered_ts, handoff_epoch)) FROM asks),
            (SELECT json_group_array(json_array(workspace, link_id, kind, sha, name, state, url, since, queued, started, finished, step))
               FROM task_link_trunk_checks),
            (SELECT json_group_array(json_array(workspace, link_id, incarnation, repo, repo_id, pr, base, slot_no, merge_sha, sample_key))
               FROM task_link_main_observations),
            (SELECT count(*) FROM unconfirmed_handoff_wakes))", [], |row| row.get(0),
    ).unwrap()
}

#[tokio::test]
async fn producer_fixture_preserves_shared_bindings_until_each_clears_and_never_rewrites_the_database()
 {
    let w = World::new();
    w.ticket("a", "Invented integration", Some("Ann"), Some("launch"));
    w.ticket("b", "Invented release", Some("Bob"), Some("launch"));
    w.ticket("c", "Invented follow-up", None, Some("downstream"));
    w.own_pr("a", None);
    let link = task_links::link_of_pr(&w.db, KEY, "atlas-example/imaginary", 42, Some(702))
        .unwrap()
        .unwrap();
    task_link_checks::record(
        &w.db,
        KEY,
        link,
        BRANCH_HEAD,
        &[
            check(CheckState::Pending, CHECK_CANARY),
            check(CheckState::Pending, "Synthetic integration"),
            CheckRead {
                queued: true,
                started: None,
                ..check(CheckState::Pending, "Synthetic packaging")
            },
            check(CheckState::Pass, "Synthetic compile"),
            check(CheckState::Pass, "Synthetic lint"),
            check(CheckState::Pass, "Synthetic types"),
            check(CheckState::Pass, "Synthetic unit tests"),
        ],
        NOW,
    )
    .unwrap();
    // Keep the accepted scenario's synthetic exact reader IDs, independent of other fixtures.
    w.db.conn()
        .execute(
            "UPDATE sqlite_sequence SET seq=240 WHERE name='blockers'",
            [],
        )
        .unwrap();
    let first = w.catalog_merge("a");
    let second = w.catalog_merge("b");
    assert_eq!([first, second], [241, 242]);
    let release = w.card(
        "b",
        "probe:release-tag-exists",
        r#"{"repo":"atlas-example/imaginary","tag":"v0.0.42"}"#,
    );
    let dep = task_deps::declare(
        &w.db,
        KEY,
        "c",
        "b",
        "Invented release prerequisite",
        "user",
        T0,
    )
    .unwrap()
    .card_id;

    let before = domain_rows(&w.db);
    let initial = w.snapshot(KEY).await;
    assert_eq!(
        domain_rows(&w.db),
        before,
        "the owner read changed domain state"
    );
    assert!(
        w.fixture.rpc.calls().is_empty(),
        "the owner read contacted the session backend"
    );
    let a = key(&initial, "a");
    let b = key(&initial, "b");
    let c = key(&initial, "c");
    let (shared, first_binding) = binding_for(&initial, first);
    let (same, second_binding) = binding_for(&initial, second);
    let release_key = binding_for(&initial, release).0;
    assert_eq!(same, shared);
    assert_ne!(first_binding["binding_key"], second_binding["binding_key"]);
    assert_ne!(release_key, shared);
    assert_eq!(list(&initial, "blockages").len(), 2);
    assert_eq!(targets(&initial, shared), BTreeSet::from([a, b]));
    assert_eq!(targets(&initial, release_key), BTreeSet::from([b]));
    assert_eq!(targets(&initial, b), BTreeSet::from([c]));
    assert_eq!(binding_for(&initial, dep).0, b);
    assert_eq!(initial["annotations"], json!([]));

    let branch_reader = owner_check_reader(&w).await;
    let expect_ci = |phase, sha| {
        json!({
            "owner_display_id": task(&initial, "a")["display_id"], "link_id": link, "phase": phase, "sha": sha,
        })
    };
    let branch_refs = json!([expect_ci("branch", BRANCH_HEAD)]);
    assert_eq!(first_binding["ci_refs"], branch_refs);
    assert_eq!(second_binding["ci_refs"], branch_refs);
    assert!(!initial.to_string().contains(CHECK_CANARY));

    task_link_checks::record_trunk(
        &w.db,
        KEY,
        link,
        TrunkCiKind::Queue,
        QUEUE_CANDIDATE,
        &[check(CheckState::Pending, CHECK_CANARY)],
        NOW,
    )
    .unwrap();
    let before_queue_read = domain_rows(&w.db);
    let queue_while_waiting = w.snapshot(KEY).await;
    assert_eq!(domain_rows(&w.db), before_queue_read);
    assert_eq!(
        queue_while_waiting, initial,
        "a legacy Queue check must not change Atlas refs or structure"
    );
    let queue_reader = owner_check_reader(&w).await;
    let queue_link = list(&queue_reader, "links")
        .iter()
        .find(|row| row["link"] == link)
        .expect("the owner reader has the exact PR link");
    let queue = list(queue_link, "trunk")
        .iter()
        .find(|row| row["kind"] == "queue")
        .expect("the legacy owner reader still exposes the Queue checks");
    assert_eq!(queue["sha"], QUEUE_CANDIDATE);
    assert_eq!(queue["checks"]["head"], QUEUE_CANDIDATE);

    w.db.conn().execute(
        "INSERT INTO merge_slot (workspace,slot_no,repo,base,slug,session,pr,head_sha,state,ordered_ts,updated_ts)
         VALUES (?1,72,'atlas-example/imaginary','main','a','Ann',42,?2,'merged',?3,?3)",
        (KEY, BRANCH_HEAD, T0),
    ).unwrap();
    crate::merge::slots::event(
        &w.db,
        KEY,
        72,
        T0,
        crate::merge::slots::event_kind::MERGED,
        "Synthetic merge",
    )
    .unwrap();
    assert_eq!(w.db.conn().execute(
        "UPDATE task_links SET state='merged', slot_no=72, merge_sha=?1 WHERE workspace=?2 AND link_id=?3",
        (MAIN_HEAD, KEY, link),
    ).unwrap(), 1);
    task_link_checks::record_trunk(
        &w.db,
        KEY,
        link,
        TrunkCiKind::Main,
        MAIN_HEAD,
        &[check(CheckState::Fail, "Synthetic legacy Main failure")],
        T0,
    )
    .unwrap();
    let main_legacy_reader = owner_check_reader(&w).await;
    let unproved_main = w.snapshot(KEY).await;
    assert!(
        binding_for(&unproved_main, first)
            .1
            .get("ci_refs")
            .is_none()
    );
    let merged = task_links::merged_since(&w.db, KEY, T0).unwrap();
    assert_eq!(merged.len(), 1);
    task_link_checks::record_main_observation(
        &w.db,
        KEY,
        &merged[0],
        Some(702),
        &[check(CheckState::Pending, CHECK_CANARY)],
        NOW,
    )
    .unwrap();
    // Normalize only the invented proof key for reproducible fixture bytes.
    let sample_key = "abf40db0ae564ca3a1c824b60a17442c";
    assert_eq!(w.db.conn().execute(
        "UPDATE task_link_main_observations SET sample_key=?1 WHERE workspace=?2 AND link_id=?3",
        (sample_key, KEY, link),
    ).unwrap(), 1);
    let main_reader = owner_check_reader(&w).await;
    let before_main_read = domain_rows(&w.db);
    let main_while_waiting = w.snapshot(KEY).await;
    assert_eq!(domain_rows(&w.db), before_main_read);
    assert_eq!(
        main_while_waiting["topology_revision"],
        initial["topology_revision"]
    );
    assert_eq!(targets(&main_while_waiting, shared), BTreeSet::from([a, b]));
    let mut main_ref = expect_ci("main", MAIN_HEAD);
    main_ref["sample_key"] = json!(sample_key);
    let main_refs = json!([main_ref]);
    assert_eq!(
        binding_for(&main_while_waiting, first).1["ci_refs"],
        main_refs
    );
    assert_eq!(
        binding_for(&main_while_waiting, second).1["ci_refs"],
        main_refs
    );
    assert!(!main_while_waiting.to_string().contains(CHECK_CANARY));

    assert!(blockers::clear(&w.db, KEY, first, "overlord", "held", T0 + 1.0).unwrap());
    let one_remaining = w.snapshot(KEY).await;
    assert_eq!(binding_for(&one_remaining, second).0, shared);
    assert_eq!(targets(&one_remaining, shared), BTreeSet::from([b]));
    assert_eq!(targets(&one_remaining, release_key), BTreeSet::from([b]));
    assert_eq!(targets(&one_remaining, b), BTreeSet::from([c]));
    assert_ne!(
        one_remaining["topology_revision"],
        initial["topology_revision"]
    );

    assert!(blockers::clear(&w.db, KEY, second, "overlord", "held", T0 + 2.0).unwrap());
    let both_cleared = w.snapshot(KEY).await;
    assert!(targets(&both_cleared, shared).is_empty());
    assert_eq!(list(&both_cleared, "blockages").len(), 1);
    assert_eq!(targets(&both_cleared, release_key), BTreeSet::from([b]));
    assert_eq!(targets(&both_cleared, b), BTreeSet::from([c]));
    assert_eq!(both_cleared["tasks"], initial["tasks"]);

    w.ticket(
        "queue",
        "Invented pending start",
        Some("Ann"),
        Some("launch"),
    );
    set_pending(&w.db, KEY, "queue", "Invented brief not for Atlas").unwrap();
    w.card("queue", "imaginary-unsupported-native", ARG_CANARY);
    let linked_question = asks::raise_handoff_question(
        &w.db,
        KEY,
        "Lead",
        &question("fixture-exact"),
        None,
        "queue",
        T0 + 1.0,
    )
    .unwrap();
    // A legacy cycle the writers now prevent. Diagnostic reads neither traverse it nor repair it.
    w.db.conn().execute(
        "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id)
         VALUES (?1, 'b', 'c', 'Synthetic legacy reverse gate', 'Ann', ?2, 900)",
        params![KEY, T0],
    ).unwrap();
    let before_cycle = domain_rows(&w.db);
    let partial = w.snapshot(KEY).await;
    assert_eq!(partial["coverage"], "partial");
    assert!(
        list(&partial, "relationships")
            .iter()
            .any(|r| r["quarantined"] == true)
    );
    assert_eq!(list(&partial, "cycles").len(), 1);
    assert!(
        list(&partial, "lanes")
            .iter()
            .any(|lane| list(lane, "pending").contains(&task(&partial, "queue")["task_key"]))
    );
    assert_eq!(
        question_binding(&partial, linked_question).1["phase"],
        "pending_answer"
    );
    assert_eq!(domain_rows(&w.db), before_cycle);

    add_many_tasks(&w.db, OTHER, 1001, "Invented cap fixture");
    let over_limit = w.sample(OTHER).await;
    assert_over_limit(&over_limit, OTHER);
    let (owner_only, chain) = owner_only_and_chain().await;
    let output = json!({
        "shared": initial, "one_remaining": one_remaining, "both_cleared": both_cleared,
        "owner_only": owner_only, "chain": chain, "partial": partial, "over_limit": over_limit.json(),
        "main_while_waiting": main_while_waiting, "branch_reader": branch_reader, "main_reader": main_reader,
        "main_legacy_reader": main_legacy_reader,
        "queue_while_waiting": queue_while_waiting, "queue_reader": queue_reader,
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/api/src/testing/fixtures/task-atlas.json");
    if std::env::var("OVERLORD_ATLAS_BLESS").as_deref() == Ok("1") {
        let text = serde_json::to_string_pretty(&output).unwrap();
        std::fs::write(&path, format!("{text}\n")).unwrap();
    }
    let committed = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    assert!(
        committed.as_ref() == Some(&output),
        "{} is not the current synthetic route fixture; set OVERLORD_ATLAS_BLESS=1 for this test",
        path.display(),
    );
}
