//! The settings page, the model list and the secrets as API routes: rows as `config get`
//! builds them, writes gated.
//!
//! Left out: "every field it answers is one the schema describes": the zod `SettingsBody` schema has no Rust
//! counterpart (the document validates requests, not answers).

use crate::tests::api_support;
use crate::vigie::client::VIGIE_USER_CALLER;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::api::setup::CatalogFn;
use crate::api::{ApiDeps, Verbs};
use crate::config::row::{VALUE, is_changed, visible_rows};
use crate::config::settings;
use crate::secrets::age::tests::throwaway_recipient;
use api_support::{As, Fixture, KEY, Session, T0, TOKEN, app, audit_rows, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::{Env, Error, FakeClock};
use overlord_db::Db;
use overlord_testkit::fake_vigie::Answer;
use serde_json::{Value, json};

const SECRET: &str = "s3cr3t-value-that-must-never-leak-0123";

fn p() -> String {
    format!("project={}", KEY.replace('/', "%2F"))
}

/// A row's own verb, recorded instead of run.
#[derive(Default)]
struct Recorder {
    ran: Mutex<Vec<Vec<String>>>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder").finish_non_exhaustive()
    }
}

impl Verbs for Recorder {
    fn run(&self, argv: &[String]) -> Result<Value, Error> {
        self.ran.lock().unwrap().push(argv.to_vec());
        Ok(Value::Null)
    }
}

impl Recorder {
    fn ran(&self) -> Vec<Vec<String>> {
        self.ran.lock().unwrap().clone()
    }
}

struct Api {
    f: Fixture,
    /// The API's environment.
    env: Env,
    app: Router,
    session: As,
    clock: FakeClock,
    catalog_reads: Arc<Mutex<usize>>,
    /// The API's own db handle, the swarm's.
    db: Arc<Mutex<Db>>,
}

/// What a test changes before the API is built.
#[derive(Default)]
struct Setup {
    verbs: Option<Arc<dyn Verbs>>,
    /// No catalog seam: `GET /models` reads the catalog of this agent dir.
    agent_dir: Option<std::path::PathBuf>,
    /// Set in the API's environment.
    env: Vec<(&'static str, String)>,
}

fn api(setup: Setup) -> Api {
    let f = Fixture::new();
    let clock = FakeClock::new(T0);
    let swarm = f.swarm(T0);
    let nodes = crate::node::link::Links::on_testdb(Arc::clone(&swarm.clock));
    let mut deps = ApiDeps::new(swarm, Arc::new(f.rpc.clone()), TOKEN, nodes);
    deps.clock = Arc::new(clock.clone());
    deps.web = Some(Fixture::web());
    for (name, value) in &setup.env {
        deps.env = deps.env.clone().with(name, value);
    }
    if let Some(verbs) = setup.verbs {
        deps.verbs = verbs;
    }
    let catalog_reads = Arc::new(Mutex::new(0));
    let reads = Arc::clone(&catalog_reads);
    let catalog: CatalogFn = Arc::new(move || {
        *reads.lock().unwrap() += 1;
        Box::pin(async {
            Ok(crate::catalog::parse(
                r#"{"models":[
                    {"provider":"p","id":"a:batch","thinking":["low","not-an-effort"]},
                    {"provider":"q","id":"b","thinking":null,"compat":{"supportsToolChoice":false}},
                    {"provider":"mimic","id":"one"}
                ]}"#,
            )
            .unwrap())
        })
    });
    match &setup.agent_dir {
        Some(dir) => {
            deps.env = deps
                .env
                .clone()
                .with("OVERLORD_AGENT_DIR", dir.to_string_lossy());
        }
        None => deps.seams.settings.fetch_catalog = Some(catalog),
    }
    deps.seams.skills.exec = Some(Arc::new(overlord_core::exec::FakeExec::new().on(
        "skill list",
        overlord_core::exec::Ran::ok(r#"{"skills":[]}"#),
    )));
    let session: Session = sign_in(&f.open_db(), T0);
    Api {
        env: deps.env.clone(),
        db: Arc::clone(&deps.db),
        app: app(deps),
        f,
        session: As::Session(session),
        clock,
        catalog_reads,
    }
}

impl Api {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        session: bool,
    ) -> api_support::Answer {
        let who = if session { &self.session } else { &As::Bearer };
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

    async fn list(&self) -> Value {
        let res = self
            .call(Method::GET, &format!("/settings?{}", p()), None, false)
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.json()
    }

    fn last_audit(
        &self,
    ) -> (
        Option<String>,
        String,
        Option<String>,
        String,
        Option<String>,
    ) {
        audit_rows(&self.f.open_db()).into_iter().next().unwrap()
    }
}

fn row_of<'v>(list: &'v Value, id: &str) -> &'v Value {
    list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

#[tokio::test]
async fn get_settings_lists_every_group_then_every_row_changed_and_visible() {
    let a = api(Setup::default());
    let rows = settings(&a.f.open_db(), &a.env, KEY).unwrap();
    let visible: HashSet<String> = visible_rows(&rows, &BTreeMap::new())
        .into_iter()
        .map(|r| r.id.clone())
        .collect();
    let body = a.list().await;
    assert!(body.get("tabs").is_none());
    let sections: Vec<&str> = body["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        sections,
        [
            "Models",
            "Roles",
            "Sessions",
            "Supervision",
            "Merge",
            "Security",
            "Nodes",
            "Memory",
            "Automation",
            "Integrations",
            "Panel",
            "Vocabulary",
            "Host"
        ]
    );
    assert_eq!(body["sections"][0]["title"], "Models and providers");
    assert_eq!(
        body["sections"][3]["lead"],
        "When Overlord decides a ticket or session is stuck, and when it nudges or tells the main session."
    );
    let ids: Vec<&str> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>());
    for (i, r) in rows.iter().enumerate() {
        let got = &body["rows"][i];
        assert_eq!(got["changed"], is_changed(r), "{}", r.id);
        assert_eq!(
            got["section"],
            serde_json::to_value(r.section).unwrap(),
            "{}",
            r.id
        );
        assert_eq!(got["visible"], visible.contains(&r.id), "{}", r.id);
    }
}

/// A Vigie row as `GET /v1/settings` answers it.
fn vigie_row(id: &str, value: &str) -> Value {
    json!({
        "id": id, "section": "Scouts", "label": id, "value": value, "source": "vigie", "applies": "live",
        "note": "", "control": {"k": "text"}, "tab": "integrations", "changed": false, "visible": true,
    })
}

#[tokio::test]
async fn integrations_holds_the_vigie_rows_and_no_scouts_while_vigie_is_off() {
    let a = api(Setup::default());
    let body = a.list().await;
    for id in [
        "vigie.enabled",
        "vigie.url",
        "vigie.home",
        "vigie.token",
        "vigie.webhook-key",
    ] {
        let row = row_of(&body, id);
        assert_eq!(
            (row["section"].clone(), row.get("part")),
            (json!("Integrations"), None),
            "{id}"
        );
    }
    assert_eq!(row_of(&body, "vigie.enabled")["value"], "off");
    let scouts: Vec<&Value> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["part"] == "Scouts")
        .collect();
    assert!(scouts.is_empty(), "{scouts:?}");
}

#[tokio::test]
async fn vigie_s_rows_join_overlord_s_while_it_is_on_each_placed_by_overlord() {
    let a = api(Setup::default());
    let fake = a.f.vigie();
    let mut slack = vigie_row("scout.source.slack", "off");
    slack["channel"] = json!("slack");
    fake.route(
        "GET",
        "/v1/settings",
        Answer::json(
            200,
            &json!([
                vigie_row("scout.fetch-limit", "50"),
                slack,
                vigie_row("scout.model", "p/a"),
                vigie_row("delivery.ntfy-url", ""),
                vigie_row("prompt.reply-draft", "default"),
            ]),
        ),
    );
    let body = a.list().await;
    let placed = |id: &str| {
        let row = row_of(&body, id);
        (row["section"].clone(), row["part"].clone())
    };
    assert_eq!(
        placed("scout.fetch-limit"),
        (json!("Integrations"), json!("Scouts"))
    );
    assert_eq!(
        placed("scout.source.slack"),
        (json!("Integrations"), json!("Scouts"))
    );
    assert_eq!(row_of(&body, "scout.source.slack")["channel"], "slack");
    assert_eq!(placed("scout.model"), (json!("Models"), Value::Null));
    assert_eq!(row_of(&body, "scout.model")["control"]["k"], "model");
    assert_eq!(
        placed("delivery.ntfy-url"),
        (json!("Integrations"), Value::Null)
    );
    assert_eq!(
        placed("prompt.reply-draft"),
        (json!("Roles"), json!("Task prompts"))
    );
    assert_eq!(placed("vigie.url"), (json!("Integrations"), Value::Null));
    assert_eq!(fake.requests_to("GET", "/v1/settings").len(), 1);
    assert_eq!(
        fake.requests_to("GET", "/v1/settings")[0].header("vigie-caller"),
        Some(VIGIE_USER_CALLER)
    );

    // Vigie answering nothing usable: Overlord's rows alone, and `vigie.url` says why.
    fake.route(
        "GET",
        "/v1/settings",
        Answer::json(500, &json!({"error": "down"})),
    );
    let down = a.list().await;
    assert!(
        down["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["section"] != "Scouts"),
        "{down}"
    );
    assert!(
        row_of(&down, "vigie.url")["warning"].is_string(),
        "{}",
        row_of(&down, "vigie.url")
    );
}

#[tokio::test]
async fn a_switch_set_on_reads_changed_and_its_reset_gives_the_default_back() {
    let a = api(Setup::default());
    let set = a
        .call(
            Method::PUT,
            &format!("/settings/processes.enabled?{}", p()),
            Some(json!({"value": "on"})),
            true,
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    let row = set.json();
    assert_eq!(
        (
            row["changed"].clone(),
            row["id"].clone(),
            row["value"].clone()
        ),
        (json!(true), json!("processes.enabled"), json!("on"))
    );
    assert_eq!(
        row_of(&a.list().await, "processes.enabled")["changed"],
        true
    );
    let (subject, verb, target, outcome, _) = a.last_audit();
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str()
        ),
        (
            Some("web:user"),
            "setting.set",
            Some("processes.enabled"),
            "ok"
        )
    );
    let reset = a
        .call(
            Method::DELETE,
            &format!("/settings/processes.enabled?{}", p()),
            None,
            true,
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text);
    assert_eq!(
        (
            reset.json()["changed"].clone(),
            reset.json()["value"].clone()
        ),
        (json!(false), json!("off"))
    );
    let (_, verb, _, outcome, _) = a.last_audit();
    assert_eq!((verb.as_str(), outcome.as_str()), ("setting.unset", "ok"));
}

/// Each kind of row the page edits (switch, choice, number, text, vocabulary, list, role access), written as the page
/// writes it, then read back as a reload reads it: the value written, marked changed.
#[tokio::test]
async fn every_kind_of_setting_written_from_the_page_reads_back_the_same_after_a_reload() {
    let fixture = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        fixture.path(),
        r#"{"efforts":{"p/a:batch":[],"q/b":[],"mimic/one":["high"]}}"#,
    )
    .unwrap();
    let a = api(Setup {
        env: vec![(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_string_lossy().into_owned(),
        )],
        ..Setup::default()
    });
    let cases = [
        ("processes.enabled", "on", "on"),
        ("memory.backend", "hindsight", "hindsight"),
        ("supervisor.no-turn-seconds", "700", "700"),
        ("navigator.model", "mimic/one:high", "mimic/one:high"),
        ("vocab.session", "knight", "knight"),
        (
            "merge.conventional-owners",
            " acme, globex ",
            "acme, globex",
        ),
        ("sessions.mcp.lead", "hindsight", "hindsight"),
        ("sessions.mcp.orchestrator", "-slack", "-slack"),
        ("sessions.skills.worker", "git-*,-lavish", "git-*,-lavish"),
    ];
    for (id, value, read) in cases {
        let set = a
            .call(
                Method::PUT,
                &format!("/settings/{id}?{}", p()),
                Some(json!({ "value": value })),
                true,
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{id}: {}", set.text);
        assert_eq!(set.json()["value"], read, "{id}: the write's answer");
        let list = a.list().await;
        let row = row_of(&list, id);
        assert_eq!(
            (row["value"].clone(), row["changed"].clone()),
            (json!(read), json!(true)),
            "{id} after a reload"
        );
    }
}

/// A fresh config shows, unchanged, each role's default: every server for the Lead, `lsp` alone for an
/// orchestrator, every server but those acting in the user's name for a worker and a documentalist; every skill but the
/// two only the documentalist loads for the others. A narrowed list reads back changed, and its reset gives that back.
fn fresh(id: &str) -> &'static str {
    let role = id.rsplit('.').next();
    if id.starts_with("sessions.mcp.") {
        return match role {
            Some("lead") => "",
            Some("orchestrator") => "lsp",
            _ => crate::session_access::MCP_DENIED_TO_TICKET_SESSIONS,
        };
    }
    if matches!(role, Some("lead" | "documentalist")) {
        ""
    } else {
        "-research,-cite-or-refuse"
    }
}

#[tokio::test]
async fn every_role_starts_with_its_default_servers_and_skills_and_a_narrowed_list_resets_to_that()
{
    let a = api(Setup::default());
    let list = a.list().await;
    for role in ["lead", "orchestrator", "worker", "documentalist"] {
        for kind in ["mcp", "skills"] {
            let id = format!("sessions.{kind}.{role}");
            let row = row_of(&list, &id);
            assert_eq!(
                (row["value"].clone(), row["changed"].clone()),
                (json!(fresh(&id)), json!(false)),
                "{id} on a fresh config"
            );
        }
    }
    for id in ["sessions.mcp.lead", "sessions.skills.orchestrator"] {
        let set = a
            .call(
                Method::PUT,
                &format!("/settings/{id}?{}", p()),
                Some(json!({ "value": "exa" })),
                true,
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{id}: {}", set.text);
        let list = a.list().await;
        assert_eq!(row_of(&list, id)["changed"], json!(true), "{id} narrowed");
        let reset = a
            .call(
                Method::DELETE,
                &format!("/settings/{id}?{}", p()),
                None,
                true,
            )
            .await;
        assert_eq!(reset.status, StatusCode::OK, "{id}: {}", reset.text);
        assert_eq!(
            (
                reset.json()["value"].clone(),
                reset.json()["changed"].clone()
            ),
            (json!(fresh(id)), json!(false)),
            "{id} reset"
        );
    }
}

#[tokio::test]
async fn a_main_only_setting_is_the_main_sessions_to_the_bearer_and_the_users_session_passes() {
    let a = api(Setup::default());
    let set = a
        .call(
            Method::PUT,
            &format!("/settings/panel.section.todos?{}", p()),
            Some(json!({"value": "off"})),
            false,
        )
        .await;
    assert_eq!(set.status, StatusCode::CONFLICT);
    assert_eq!(
        set.error(),
        "only Lead, this workspace's main session, changes which panel sections show, and whether the scouts run: message it what should change"
    );
    let (_, verb, _, outcome, _) = a.last_audit();
    assert_eq!(
        (verb.as_str(), outcome.as_str()),
        ("setting.set", "refused")
    );
    let unset = a
        .call(
            Method::DELETE,
            &format!("/settings/panel.section.todos?{}", p()),
            None,
            false,
        )
        .await;
    assert_eq!(unset.status, StatusCode::CONFLICT);
    assert_eq!(
        unset.error(),
        "only Lead, this workspace's main session, changes which panel sections show, and whether the scouts run: message it what should change"
    );
    let (_, verb, _, outcome, _) = a.last_audit();
    assert_eq!(
        (verb.as_str(), outcome.as_str()),
        ("setting.unset", "refused")
    );
    let user = a
        .call(
            Method::PUT,
            &format!("/settings/panel.section.todos?{}", p()),
            Some(json!({"value": "off"})),
            true,
        )
        .await;
    assert_eq!(user.status, StatusCode::OK, "{}", user.text);
}

#[tokio::test]
async fn an_unknown_setting_is_409_in_config_sets_words() {
    let a = api(Setup::default());
    let res = a
        .call(
            Method::PUT,
            &format!("/settings/no.such?{}", p()),
            Some(json!({"value": "x"})),
            false,
        )
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert!(res.error().contains("no setting"), "{}", res.error());
}

fn add_nightly(f: &Fixture) {
    f.open_db()
        .conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts)
             VALUES (?, 'nightly', '0 3 * * *', 'backup.run', '{}', 1, ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
}

fn nightly_enabled(f: &Fixture) -> i64 {
    f.open_db()
        .conn()
        .query_row(
            "SELECT enabled FROM crons WHERE workspace=? AND name='nightly'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn a_schedules_switch_flips_through_overlord_cron_run_against_overlordds_db() {
    let a = api(Setup::default());
    add_nightly(&a.f);
    let path = format!("/settings/cron.nightly.enabled?{}", p());
    let off = a
        .call(Method::PUT, &path, Some(json!({"value": "off"})), true)
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    assert_eq!(off.json()["value"], "off");
    assert_eq!(nightly_enabled(&a.f), 0);
    let on = a
        .call(Method::PUT, &path, Some(json!({"value": "on"})), true)
        .await;
    assert_eq!(on.json()["value"], "on", "{}", on.text);
    assert_eq!(nightly_enabled(&a.f), 1);
    let (subject, verb, _, outcome, _) = a.last_audit();
    assert_eq!(
        (subject.as_deref(), verb.as_str(), outcome.as_str()),
        (Some("web:user"), "setting.set", "ok")
    );
}

#[tokio::test]
async fn each_own_verb_row_runs_its_verb_for_the_users_session_and_its_reset_too() {
    let recorder = Arc::new(Recorder::default());
    let a = api(Setup {
        verbs: Some(Arc::<Recorder>::clone(&recorder)),
        ..Setup::default()
    });
    add_nightly(&a.f);
    let rows = settings(&a.f.open_db(), &a.env, KEY).unwrap();
    let own: Vec<_> = rows
        .iter()
        .filter(|r| {
            let first = r
                .toggle
                .as_ref()
                .map(|t| &t.on)
                .or(r.set.as_ref())
                .and_then(|argv| argv.first());
            first.is_some_and(|w| w != "config")
        })
        .collect();
    let mut ids: Vec<&str> = own.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "cron.nightly",
            "cron.nightly.enabled",
            "prompt.chat-titles",
            "prompt.footprint-rank",
            "prompt.voice",
            "prompt.watcher-state",
            "workspace.name"
        ]
    );
    for r in &own {
        // A switch flips to its other side; a typed row takes "x", a prompt a text that opens like a flag (a bullet), which
        // its argv carries in `--text=` so the parser takes it as the value.
        let typed = if r.id.starts_with("prompt.") {
            "- x"
        } else {
            "x"
        };
        let (value, argv) = match &r.toggle {
            Some(t) if t.enabled => ("off", t.off.clone()),
            Some(t) => ("on", t.on.clone()),
            None => (
                typed,
                r.set
                    .clone()
                    .unwrap()
                    .into_iter()
                    .map(|w| w.replace(VALUE, typed))
                    .collect(),
            ),
        };
        if r.id.starts_with("prompt.") {
            assert!(argv.iter().any(|w| w == "--text=- x"), "{argv:?}");
        }
        let path = format!("/settings/{}?{}", r.id, p());
        let bearer = a
            .call(Method::PUT, &path, Some(json!({ "value": value })), false)
            .await;
        let refusal = if crate::config::user_decides(&r.id) {
            format!(
                "only the user's signed-in panel changes {}: its row in Settings",
                r.id
            )
        } else {
            format!("{} has its own verb: overlord {}", r.id, argv.join(" "))
        };
        assert_eq!((r.id.as_str(), bearer.error()), (r.id.as_str(), refusal));
        let user = a
            .call(Method::PUT, &path, Some(json!({ "value": value })), true)
            .await;
        assert_eq!(
            (r.id.as_str(), user.status, recorder.ran().last().cloned()),
            (r.id.as_str(), StatusCode::OK, Some(argv)),
            "{}",
            user.text
        );
    }
    // A prompt row's reset is its verb giving the shipped text back.
    let resettable: Vec<_> = own.iter().filter(|r| r.unset.is_some()).collect();
    assert_eq!(
        resettable.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [
            "prompt.voice",
            "prompt.footprint-rank",
            "prompt.watcher-state",
            "prompt.chat-titles"
        ]
    );
    for r in resettable {
        let reset = a
            .call(
                Method::DELETE,
                &format!("/settings/{}?{}", r.id, p()),
                None,
                true,
            )
            .await;
        assert_eq!(
            (r.id.as_str(), reset.status, recorder.ran().last().cloned()),
            (r.id.as_str(), StatusCode::OK, r.unset.clone())
        );
    }
}

/// Whether the API's db was free each time a row's own verb ran.
#[derive(Default)]
struct LockProbe {
    db: OnceLock<Arc<Mutex<Db>>>,
    free: Mutex<Vec<bool>>,
}

impl std::fmt::Debug for LockProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockProbe").finish_non_exhaustive()
    }
}

impl Verbs for LockProbe {
    fn run(&self, _argv: &[String]) -> Result<Value, Error> {
        let free = self.db.get().is_some_and(|db| db.try_lock().is_ok());
        self.free.lock().unwrap().push(free);
        Ok(Value::Null)
    }
}

#[tokio::test]
async fn a_rows_own_verb_runs_with_the_apis_db_free() {
    let probe = Arc::new(LockProbe::default());
    let a = api(Setup {
        verbs: Some(Arc::<LockProbe>::clone(&probe)),
        ..Setup::default()
    });
    probe.db.set(Arc::clone(&a.db)).unwrap();
    let path = format!("/settings/prompt.voice?{}", p());
    let set = a
        .call(Method::PUT, &path, Some(json!({ "value": "x" })), true)
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    assert_eq!(set.json()["id"], "prompt.voice");
    let reset = a.call(Method::DELETE, &path, None, true).await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text);
    assert_eq!(reset.json()["id"], "prompt.voice");
    assert_eq!(*probe.free.lock().unwrap(), [true, true]);
}

#[tokio::test]
async fn a_setting_vigie_owns_is_written_there_for_the_bearer_too_and_audited_without_a_secret() {
    let a = api(Setup::default());
    let fake = a.f.vigie();
    let path = format!("/settings/scout.source.slack?{}", p());
    let mut on = vigie_row("scout.source.slack", "on");
    on["control"] = json!({"k": "switch"});
    fake.route(
        "PUT",
        "/v1/settings/scout.source.slack",
        Answer::json(200, &on),
    );
    let set = a
        .call(Method::PUT, &path, Some(json!({"value": "on"})), true)
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    assert_eq!(set.json()["value"], "on");
    assert_eq!(
        fake.requests_to("PUT", "/v1/settings/scout.source.slack")[0].json(),
        json!({"value": "on"})
    );
    let (subject, verb, target, outcome, detail) = a.last_audit();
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
            "setting.set",
            Some("scout.source.slack"),
            "ok",
            Some("on")
        )
    );

    let mut token = vigie_row("delivery.ntfy-token", "set");
    token["secret"] = json!(true);
    fake.route(
        "PUT",
        "/v1/settings/delivery.ntfy-token",
        Answer::json(200, &token),
    );
    let secret = a
        .call(
            Method::PUT,
            &format!("/settings/delivery.ntfy-token?{}", p()),
            Some(json!({"value": SECRET})),
            true,
        )
        .await;
    assert_eq!(secret.status, StatusCode::OK, "{}", secret.text);
    assert!(!format!("{:?}", audit_rows(&a.f.open_db())).contains(SECRET));

    fake.route(
        "DELETE",
        "/v1/settings/scout.source.slack",
        Answer::json(404, &json!({"error": "no such setting"})),
    );
    let unset = a.call(Method::DELETE, &path, None, true).await;
    assert_eq!(unset.status, StatusCode::NOT_FOUND, "{}", unset.text);
}

#[tokio::test]
async fn a_setting_vigie_owns_is_refused_while_vigie_is_off_and_nothing_is_written_locally() {
    let a = api(Setup::default());
    let path = format!("/settings/scout.source.slack?{}", p());
    let set = a
        .call(Method::PUT, &path, Some(json!({"value": "on"})), true)
        .await;
    assert_eq!(set.status, StatusCode::CONFLICT, "{}", set.text);
    assert_eq!(
        set.error(),
        "no setting 'scout.source.slack': overlord config get lists them"
    );
    let unset = a.call(Method::DELETE, &path, None, true).await;
    assert_eq!(unset.status, StatusCode::CONFLICT, "{}", unset.text);
    let (_, verb, _, outcome, _) = a.last_audit();
    assert_eq!(
        (verb.as_str(), outcome.as_str()),
        ("setting.unset", "refused")
    );
}

#[tokio::test]
async fn a_listed_scout_is_removed_on_vigie_for_the_users_session_alone() {
    let a = api(Setup::default());
    let fake = a.f.vigie();
    fake.route(
        "POST",
        "/v1/settings/scout.source.slack/remove",
        Answer::json(200, &json!({ "removed": "scout.source.slack" })),
    );
    let path = format!("/settings/scout.source.slack/remove?{}", p());
    let bearer = a.call(Method::POST, &path, None, false).await;
    assert_eq!(
        bearer.error(),
        format!(
            "scout.source.slack is removed by its own verb: overlord scout remove --project {KEY} --source slack"
        )
    );
    assert_eq!(fake.requests().len(), 0);
    let user = a.call(Method::POST, &path, None, true).await;
    assert_eq!(user.status, StatusCode::OK, "{}", user.text);
    assert_eq!(user.json(), json!({ "removed": "scout.source.slack" }));
    let (_, verb, _, outcome, _) = a.last_audit();
    assert_eq!((verb.as_str(), outcome.as_str()), ("setting.remove", "ok"));
    for id in ["secret.perso.NTFY_TOKEN", "panel.interval"] {
        let refused = a
            .call(
                Method::POST,
                &format!("/settings/{id}/remove?{}", p()),
                None,
                true,
            )
            .await;
        assert_eq!((id, refused.status), (id, StatusCode::CONFLICT));
    }
    assert_eq!(fake.requests().len(), 1);
}

#[tokio::test]
async fn stores_a_secret_that_no_listing_answer_or_audit_row_ever_shows() {
    let a = api(Setup {
        env: vec![("OVERLORD_BACKUP_RECIPIENT", throwaway_recipient())],
        ..Setup::default()
    });
    let res = a
        .call(
            Method::PUT,
            "/secrets/perso/TEST_TOKEN",
            Some(json!({"value": SECRET})),
            true,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json(),
        json!({"name": "TEST_TOKEN", "scope": "perso", "set": true})
    );
    let listed = a
        .call(Method::GET, &format!("/settings?{}", p()), None, false)
        .await;
    assert!(!listed.text.contains(SECRET));
    let row = row_of(&listed.json(), "secret.perso.TEST_TOKEN").clone();
    assert_eq!(
        (row["changed"].clone(), row["value"].clone()),
        (json!(false), json!("set"))
    );
    let (_, verb, target, outcome, detail) = a.last_audit();
    assert_eq!(
        (
            verb.as_str(),
            target.as_deref(),
            outcome.as_str(),
            detail.as_deref()
        ),
        (
            "secret.set",
            Some("perso/TEST_TOKEN"),
            "ok",
            Some("perso/TEST_TOKEN")
        )
    );
    assert!(!format!("{:?}", audit_rows(&a.f.open_db())).contains(SECRET));
}

#[tokio::test]
async fn deletes_a_stored_secret_and_one_not_stored_is_404() {
    let a = api(Setup {
        env: vec![("OVERLORD_BACKUP_RECIPIENT", throwaway_recipient())],
        ..Setup::default()
    });
    a.call(
        Method::PUT,
        "/secrets/work/TEST_TOKEN",
        Some(json!({"value": SECRET})),
        true,
    )
    .await;
    let gone = a
        .call(Method::DELETE, "/secrets/work/TEST_TOKEN", None, true)
        .await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
    assert_eq!(
        gone.json(),
        json!({"name": "TEST_TOKEN", "scope": "work", "set": false})
    );
    let (_, verb, _, _, detail) = a.last_audit();
    assert_eq!(
        (verb.as_str(), detail.as_deref()),
        ("secret.delete", Some("work/TEST_TOKEN"))
    );
    let again = a
        .call(Method::DELETE, "/secrets/work/TEST_TOKEN", None, true)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn takes_a_body_past_64_kib_refuses_a_value_past_the_stores_and_a_body_past_128_kib() {
    let a = api(Setup::default());
    let big = a
        .call(
            Method::PUT,
            "/secrets/perso/BIG",
            Some(json!({"value": "x".repeat(100 * 1024)})),
            true,
        )
        .await;
    assert_eq!(big.status, StatusCode::CONFLICT);
    assert_eq!(big.error(), "the value is 102400 bytes; at most 65536");
    let huge = a
        .call(
            Method::PUT,
            "/secrets/perso/BIG",
            Some(json!({"value": "x".repeat(200 * 1024)})),
            true,
        )
        .await;
    assert_eq!(huge.status, StatusCode::PAYLOAD_TOO_LARGE);
    let elsewhere = a
        .call(
            Method::PUT,
            &format!("/settings/processes.enabled?{}", p()),
            Some(json!({"value": "x".repeat(70 * 1024)})),
            true,
        )
        .await;
    assert_eq!(elsewhere.status, StatusCode::PAYLOAD_TOO_LARGE);
}

impl Api {
    /// The callers that hold only a token a session can read off the host: the bearer and a user's client token.
    fn token_holders(&self) -> [As; 2] {
        let user = crate::store::tokens::mint_user_token(&self.f.open_db(), "laptop", T0).unwrap();
        [As::Bearer, As::Header(format!("Bearer {user}"))]
    }

    async fn send_as(
        &self,
        who: &As,
        method: Method,
        path: &str,
        body: Option<Value>,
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

/// The bearer and the client tokens sit in files every session reads: neither stores nor deletes a secret, the
/// user's signed-in panel does both.
#[tokio::test]
async fn only_the_users_signed_in_panel_stores_or_deletes_a_secret() {
    let a = api(Setup {
        env: vec![("OVERLORD_BACKUP_RECIPIENT", throwaway_recipient())],
        ..Setup::default()
    });
    let path = "/secrets/work/TEST_TOKEN";
    let value = json!({ "value": SECRET });
    for who in a.token_holders() {
        let put = a
            .send_as(&who, Method::PUT, path, Some(value.clone()))
            .await;
        assert_eq!(put.status, StatusCode::CONFLICT, "{}", put.text);
        assert_eq!(
            put.error(),
            "only the user's signed-in panel stores a secret: Settings → Security"
        );
    }
    let stored = a.call(Method::PUT, path, Some(value), true).await;
    assert_eq!(stored.status, StatusCode::OK, "{}", stored.text);
    for who in a.token_holders() {
        let delete = a.send_as(&who, Method::DELETE, path, None).await;
        assert_eq!(delete.status, StatusCode::CONFLICT, "{}", delete.text);
    }
    let gone = a.call(Method::DELETE, path, None, true).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
}

/// A setting only the user decides (here `merge.`) is the user's signed-in panel's to write or reset: the bearer and a
/// client token are refused. Any other setting stays theirs, as before (`supervisor.`; `user.name` keeps its main
/// session's gate).
#[tokio::test]
async fn a_setting_only_the_user_decides_is_the_signed_in_panels_and_the_others_stay_open_to_tokens()
 {
    let a = api(Setup::default());
    let decided = format!("/settings/merge.ticket-ttl-minutes?{}", p());
    let open = format!("/settings/supervisor.stuck-minutes?{}", p());
    for who in a.token_holders() {
        let set = a
            .send_as(&who, Method::PUT, &decided, Some(json!({"value": "30"})))
            .await;
        assert_eq!(set.status, StatusCode::CONFLICT, "{}", set.text);
        assert_eq!(
            set.error(),
            "only the user's signed-in panel changes merge.ticket-ttl-minutes: its row in Settings"
        );
        let unset = a.send_as(&who, Method::DELETE, &decided, None).await;
        assert_eq!(unset.status, StatusCode::CONFLICT, "{}", unset.text);
        let other = a
            .send_as(&who, Method::PUT, &open, Some(json!({"value": "30"})))
            .await;
        assert_eq!(other.status, StatusCode::OK, "{}", other.text);
        let name = a
            .send_as(
                &who,
                Method::PUT,
                &format!("/settings/user.name?{}", p()),
                Some(json!({"value": "Loup"})),
            )
            .await;
        assert!(
            name.error()
                .starts_with("only Lead, this workspace's main session"),
            "{}",
            name.text
        );
    }
    let set = a
        .call(Method::PUT, &decided, Some(json!({"value": "30"})), true)
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    let unset = a.call(Method::DELETE, &decided, None, true).await;
    assert_eq!(unset.status, StatusCode::OK, "{}", unset.text);
}

#[tokio::test]
async fn a_bad_scope_is_400_and_a_bad_name_409_neither_echoing_the_value() {
    let a = api(Setup::default());
    let scope = a
        .call(
            Method::PUT,
            "/secrets/home/TEST_TOKEN",
            Some(json!({"value": SECRET})),
            true,
        )
        .await;
    assert_eq!(scope.status, StatusCode::BAD_REQUEST);
    let name = a
        .call(
            Method::PUT,
            "/secrets/perso/lower",
            Some(json!({"value": SECRET})),
            true,
        )
        .await;
    assert_eq!(name.status, StatusCode::CONFLICT);
    assert!(!name.text.contains(SECRET));
    assert!(!format!("{:?}", audit_rows(&a.f.open_db())).contains(SECRET));
}

#[tokio::test]
async fn models_lists_exact_picker_levels_and_reads_the_catalog_once_a_minute() {
    let fixture = tempfile::NamedTempFile::new().unwrap();
    let efforts = json!({
        "p/a:batch": ["off", "low", "not-an-effort"],
        "q/b": [],
        "mimic/one": ["auto", "high"],
    });
    std::fs::write(
        fixture.path(),
        json!({"efforts": efforts, "no_tools": ["q/b", "disabled/no-tools"]}).to_string(),
    )
    .unwrap();
    let a = api(Setup {
        env: vec![(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_string_lossy().into_owned(),
        )],
        ..Setup::default()
    });
    let first = a.call(Method::GET, "/models", None, false).await;
    let expected = json!({
        "models": ["p/a:batch", "q/b", "mimic/one"],
        "no_tool_choice": ["q/b"],
        "no_tools": ["q/b"],
        "efforts": efforts,
        "thinking": {"p/a:batch": ["low"], "mimic/one": ["high"]},
        "command_efforts": {"p/a:batch": ["low"], "mimic/one": ["auto", "high"]},
    });
    assert_eq!(first.json(), expected);
    let cached = a.call(Method::GET, "/models", None, false).await;
    assert_eq!(cached.json(), expected);
    assert_eq!(*a.catalog_reads.lock().unwrap(), 1);
    a.clock.advance(Duration::from_secs(61));
    a.call(Method::GET, "/models", None, false).await;
    assert_eq!(*a.catalog_reads.lock().unwrap(), 2);
}

#[tokio::test]
async fn panel_model_rows_refuse_unusable_routes_without_overwriting_saved_effort() {
    let fixture = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        fixture.path(),
        r#"{"efforts":{"p/a:batch":["off","low"],"q/b":[],"mimic/one":["auto","high"]},
            "bare_efforts":{"mimic/one":["auto","high"],"mimic/one:high":[]},"no_tools":["q/b"]}"#,
    )
    .unwrap();
    let a = api(Setup {
        env: vec![(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_string_lossy().into_owned(),
        )],
        ..Setup::default()
    });
    let cases = [
        ("navigator.model", "p/a:batch:low", "p/a:batch:off"),
        ("schedules.model", "mimic/one:auto", "mimic/one:high"),
        ("model.fallback", "p/a:batch:off", "missing/provider:off"),
        ("watchers.model", "mimic/one:high", "mimic/one:auto"),
        ("watchers.model", "mimic/one:high", "q/b"),
    ];
    for (id, valid, invalid) in cases {
        let path = format!("/settings/{id}?{}", p());
        let stored = a
            .call(Method::PUT, &path, Some(json!({"value": valid})), true)
            .await;
        assert_eq!(stored.status, StatusCode::OK, "{id}: {}", stored.text);
        let refused = a
            .call(Method::PUT, &path, Some(json!({"value": invalid})), true)
            .await;
        assert_eq!(
            refused.status,
            StatusCode::CONFLICT,
            "{id}: {}",
            refused.text
        );
        assert_eq!(row_of(&a.list().await, id)["value"], valid, "{id}");
    }

    let command = a
        .call(Method::GET, "/models?kind=command", None, false)
        .await;
    assert_eq!(
        command.json()["command_efforts"]["mimic/one"],
        json!(["auto"])
    );
    let cached = a.call(Method::GET, "/models", None, false).await;
    assert_eq!(cached.json()["efforts"]["p/a:batch"], json!(["off", "low"]));
    std::fs::write(
        fixture.path(),
        r#"{"efforts":{"p/a:batch":["off","low"],"p/a:batch:low":[]}}"#,
    )
    .unwrap();
    let refused = a
        .call(
            Method::PUT,
            &format!("/settings/navigator.model/model?{}", p()),
            Some(json!({"model": "p/a:batch", "thinking": "low"})),
            true,
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(
        row_of(&a.list().await, "navigator.model")["value"],
        "p/a:batch:low"
    );
}

#[tokio::test]
async fn panel_fallback_saves_the_exact_pair_and_legacy_writes_clear_its_witness() {
    let fixture = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        fixture.path(),
        r#"{"models":[{"provider":"p","id":"m"},{"provider":"p","id":"m:high"},{"provider":"mimic","id":"vendor/model:high"}],
            "efforts":{"p/m":["high"],"p/m:high":[],"mimic/vendor/model:high":[]}}"#,
    )
    .unwrap();
    let a = api(Setup {
        env: vec![(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_string_lossy().into_owned(),
        )],
        agent_dir: Some(fixture.path().parent().unwrap().to_path_buf()),
        ..Setup::default()
    });
    let selected = json!({"model": "p/m", "thinking": "high"});
    let route = format!("/settings/model.fallback/model?{}", p());
    let saved = a
        .call(Method::PUT, &route, Some(selected.clone()), true)
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text);
    assert_eq!(saved.json()["value"], "p/m:high");
    assert_eq!(a.list().await["modelChoices"]["model.fallback"], selected);

    let chat = a.call(Method::GET, "/models", None, false).await;
    assert_eq!(
        chat.json()["no_messages"],
        json!(["mimic/vendor/model:high"])
    );
    let refused = a
        .call(
            Method::PUT,
            &format!("/settings/watchers.model/model?{}", p()),
            Some(json!({"model": "mimic/vendor/model:high", "thinking": null})),
            true,
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    let unchanged = a
        .call(
            Method::PUT,
            &format!("/settings/model.fallback?{}", p()),
            Some(json!({"value": "p/m:high"})),
            true,
        )
        .await;
    assert_eq!(unchanged.status, StatusCode::OK, "{}", unchanged.text);
    assert!(a.list().await.get("modelChoices").is_none());
}

#[tokio::test]
async fn embedding_picker_and_setting_accept_only_exact_advertised_embedding_ids() {
    use crate::config::stored::{MEMORY_API_MODEL, MEMORY_API_MODEL_DEFAULT};
    use crate::mimic::config::{URL_SETTING, write_key};
    use crate::store::stored::store_value;
    use overlord_core::http::HttpRoute;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const MIMIC: &str = "http://embedding-catalog.test";
    const NATIVE: &str = "test-provider/vendor/native-embed:literal";
    let fixture = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        fixture.path(),
        json!({
            "models": [
                {"provider": "test-provider", "id": "vendor/native-embed:literal", "kind": "embedding"},
                {"provider": "test-provider", "id": "native-chat", "kind": "chat"},
                {"provider": "vendor", "id": "embed", "kind": "embedding"},
                {"provider": "vendor", "id": "embed\u{feff}", "kind": "embedding"},
            ],
            "efforts": {"p/a:batch": [], "q/b": [], "mimic/one": []},
        })
        .to_string(),
    )
    .unwrap();
    let a = api(Setup {
        env: vec![
            (URL_SETTING, MIMIC.to_owned()),
            (
                crate::catalog::CATALOG_ENV,
                fixture.path().to_string_lossy().into_owned(),
            ),
        ],
        ..Setup::default()
    });
    write_key(&a.env, "synthetic-gateway-key").unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let heard = Arc::clone(&reads);
    a.env.http_routes().serve(
        MIMIC,
        HttpRoute::from_fn(move |request| {
            assert_eq!(request.method(), Method::GET);
            assert_eq!(request.uri().path(), "/v1/models");
            assert_eq!(
                request.headers()["authorization"],
                "Bearer synthetic-gateway-key"
            );
            heard.fetch_add(1, Ordering::Relaxed);
            let page = match request.uri().query() {
                Some("limit=1000") => json!({
                    "data": [{"id": "chat-only"}, {"id": "zero-dim", "dimensions": 0}],
                    "has_more": true,
                    "last_id": "zero-dim",
                }),
                Some("limit=1000&after_id=zero-dim") => json!({
                    "data": [
                        {"id": "raw-embedding-v1", "dimensions": 256},
                        {"id": "vendor/embed", "dimensions": 256},
                        {"id": "\u{feff}unroundtrippable", "dimensions": 256},
                        {"id": "other-chat"},
                    ],
                    "has_more": false,
                }),
                query => panic!("unexpected catalog query: {query:?}"),
            };
            http::Response::new(page.to_string().into_bytes())
        }),
    );

    store_value(
        &a.f.open_db(),
        KEY,
        MEMORY_API_MODEL,
        "legacy-embedding",
        T0,
    )
    .unwrap();
    let list = a.list().await;
    let legacy = row_of(&list, MEMORY_API_MODEL);
    assert_eq!(legacy["control"]["k"], "model");
    assert_eq!(legacy["value"], "legacy-embedding");
    let unauth = send(
        &a.app,
        Method::GET,
        "/api/models?kind=embedding",
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(unauth.status, StatusCode::UNAUTHORIZED);
    let chat = a.call(Method::GET, "/models", None, false).await;
    assert_eq!(
        chat.json()["models"],
        json!(["p/a:batch", "q/b", "mimic/one"])
    );
    assert_eq!(reads.load(Ordering::Relaxed), 0);

    let path = format!("/settings/{MEMORY_API_MODEL}?{}", p());
    let saved = a
        .call(
            Method::PUT,
            &path,
            Some(json!({"value": "raw-embedding-v1"})),
            true,
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text);
    assert_eq!(saved.json()["value"], "raw-embedding-v1");

    let catalog = a
        .call(Method::GET, "/models?kind=embedding", None, false)
        .await;
    assert_eq!(
        catalog.json(),
        json!({
            "models": ["raw-embedding-v1", "mimic/vendor/embed", NATIVE, "vendor/embed"],
            "no_tool_choice": [],
            "efforts": {"raw-embedding-v1": [], "mimic/vendor/embed": [], (NATIVE): [], "vendor/embed": []},
        })
    );
    for invalid in [
        "raw-embedding-v1:high",
        "mimic/raw-embedding-v1",
        "chat-only",
        "zero-dim",
        "test-provider/native-chat",
    ] {
        let refused = a
            .call(Method::PUT, &path, Some(json!({"value": invalid})), true)
            .await;
        assert_eq!(
            refused.status,
            StatusCode::CONFLICT,
            "{invalid}: {}",
            refused.text
        );
    }
    assert_eq!(
        row_of(&a.list().await, MEMORY_API_MODEL)["value"],
        "raw-embedding-v1"
    );
    // The first write warms the listing cache; each subsequent write still reads both live pages.
    assert_eq!(reads.load(Ordering::Relaxed), 12);

    a.clock.advance(Duration::from_secs(61));
    a.env.http_routes().serve(MIMIC, HttpRoute::Refused);
    let native_only = a
        .call(Method::GET, "/models?kind=embedding", None, false)
        .await;
    assert_eq!(
        native_only.json()["models"],
        json!([NATIVE, "vendor/embed"])
    );
    let saved = a
        .call(Method::PUT, &path, Some(json!({"value": NATIVE})), true)
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text);
    assert_eq!(saved.json()["value"], NATIVE);

    a.clock.advance(Duration::from_secs(61));
    std::fs::write(fixture.path(), "broken catalog").unwrap();
    let unavailable = a
        .call(Method::GET, "/models?kind=embedding", None, false)
        .await;
    assert_eq!(unavailable.status, StatusCode::CONFLICT);
    let reset = a.call(Method::DELETE, &path, None, true).await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.text);
    assert_eq!(reset.json()["value"], MEMORY_API_MODEL_DEFAULT);
}

#[tokio::test]
async fn vigie_catalog_keeps_literal_ids_visible_to_parsing_and_filters_available_routes() {
    let fixture = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        fixture.path(),
        json!({"efforts": {"p/a:batch": ["low"], "q/b": [], "mimic/one": ["high"]}}).to_string(),
    )
    .unwrap();
    let a = api(Setup {
        env: vec![(
            crate::catalog::CATALOG_ENV,
            fixture.path().to_string_lossy().into_owned(),
        )],
        ..Setup::default()
    });
    let fake = a.f.vigie();
    fake.route(
        "GET",
        "/v1/health",
        Answer::json(200, &json!({"version": "0.3.1"})),
    );
    let old = a
        .call(Method::GET, "/models?kind=vigie", None, false)
        .await
        .json();
    let ids = json!(["p/a:batch", "q/b", "mimic/one"]);
    assert_eq!(old["models"], ids);
    assert_eq!(old["no_messages"], json!(["p/a:batch", "q/b"]));
    assert!(old["notice"].as_str().unwrap().contains("Direct providers"));
    assert_eq!(
        a.call(Method::GET, "/models", None, false).await.json()["models"],
        json!(["p/a:batch", "q/b", "mimic/one"])
    );

    fake.route(
        "GET",
        "/v1/health",
        Answer::json(200, &json!({"omp_model_selectors": true})),
    );
    let new = a
        .call(Method::GET, "/models?kind=vigie", None, false)
        .await
        .json();
    assert_eq!(new["models"], ids);
    assert_eq!(new["no_messages"], json!(["p/a:batch"]));
    assert_eq!(new["thinking"], json!({"mimic/one": ["high"]}));
    assert!(new["notice"].as_str().unwrap().contains("default effort"));
}

#[tokio::test]
async fn an_allowlist_is_read_on_vigie_for_the_users_session_alone() {
    let a = api(Setup::default());
    let fake = a.f.vigie();
    let listed = json!({
        "available": [{"id": "2@s.whatsapp.net", "label": "Dad"}],
        "error": null,
        "selected": [{"id": "1@s.whatsapp.net", "label": "Mum"}],
    });
    fake.route("GET", "/v1/allowlists/whatsapp", Answer::json(200, &listed));
    let bearer = a
        .call(Method::GET, "/settings/allowlists/whatsapp", None, false)
        .await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    assert!(!bearer.text.contains("Mum"));
    assert!(
        fake.requests().is_empty(),
        "the bearer's read never reaches Vigie"
    );
    let user = a
        .call(Method::GET, "/settings/allowlists/whatsapp", None, true)
        .await;
    assert_eq!(user.status, StatusCode::OK, "{}", user.text);
    assert_eq!(user.json(), listed);
    let unknown = a
        .call(Method::GET, "/settings/allowlists/gmail", None, true)
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{}", unknown.text);

    let off = api(Setup::default());
    let refused = off
        .call(Method::GET, "/settings/allowlists/whatsapp", None, true)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(
        refused.error().starts_with("to-dos are off"),
        "{}",
        refused.error()
    );
}

#[tokio::test]
async fn a_chat_added_and_removed_from_the_page_leaves_its_name_in_no_audit_row() {
    let a = api(Setup::default());
    let fake = a.f.vigie();
    let mut row = vigie_row("scout.whatsapp", "1 chats");
    row["control"] = json!({"k": "allowlist", "source": "whatsapp"});
    fake.route(
        "PUT",
        "/v1/settings/scout.whatsapp",
        Answer::json(200, &row),
    );
    let path = format!("/settings/scout.whatsapp?{}", p());
    let add = a
        .call(
            Method::PUT,
            &path,
            Some(json!({"value": "+33611112222@s.whatsapp.net Auntie Zelda"})),
            true,
        )
        .await;
    assert_eq!(add.status, StatusCode::OK, "{}", add.text);
    assert_eq!(add.json()["value"], "1 chats");
    let (_, _, target, outcome, detail) = a.last_audit();
    assert_eq!(
        (detail.as_deref(), outcome.as_str(), target.as_deref()),
        (Some("added one"), "ok", Some("scout.whatsapp"))
    );
    let drop = a
        .call(
            Method::PUT,
            &path,
            Some(json!({"value": "-33611112222@s.whatsapp.net"})),
            true,
        )
        .await;
    assert_eq!(drop.status, StatusCode::OK, "{}", drop.text);
    let (_, _, _, outcome, detail) = a.last_audit();
    assert_eq!(
        (detail.as_deref(), outcome.as_str()),
        (Some("removed one"), "ok")
    );
    let audit = format!("{:?}", audit_rows(&a.f.open_db()));
    assert!(!audit.contains("Zelda"));
    assert!(!audit.contains("33611112222"));
}

impl Api {
    async fn role_access(&self) -> Value {
        let res = self
            .call(Method::GET, &format!("/role-access?{}", p()), None, true)
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.json()
    }

    async fn set(&self, id: &str, value: &str) {
        let res = self
            .call(
                Method::PUT,
                &format!("/settings/{id}?{}", p()),
                Some(json!({ "value": value })),
                true,
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{id}: {}", res.text);
    }

    /// `session` runs, started with `overlays` as its `--config` access overlays.
    fn runs(&self, session: &str, overlays: &[std::path::PathBuf]) {
        let mut status = api_support::running(session);
        status.argv = vec![
            "omp".to_owned(),
            "--config".to_owned(),
            "/r/omp/config.yml".to_owned(),
        ];
        for overlay in overlays {
            status.argv.push("--config".to_owned());
            status.argv.push(overlay.to_string_lossy().into_owned());
        }
        self.f
            .rpc
            .0
            .lock()
            .unwrap()
            .children
            .insert(session.to_owned(), Some(status));
    }
}

#[tokio::test]
async fn role_access_lists_the_installed_names_and_says_which_running_session_awaits_its_restart() {
    use crate::profile::Profile;
    use crate::session_access::overlay_for;
    let a = api(Setup::default());
    let agent = overlord_core::version::agent_dir(&a.env);
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp.json"),
        r#"{"mcpServers":{"exa":{"command":"x"},"slack":{"url":"https://s.example/mcp","enabled":false}}}"#,
    )
    .unwrap();
    let lead = overlay_for(&a.f.open_db(), &a.env, KEY, Profile::Lead).unwrap();
    let worker = overlay_for(&a.f.open_db(), &a.env, KEY, Profile::Worker).unwrap();
    a.runs("Lead", lead.as_slice());
    a.runs("Ann", worker.as_slice());

    assert!(
        !crate::config::daemon::DaemonFile::of(&a.env)
            .path()
            .exists(),
        "a host with no Vigie config at all"
    );
    let read = a.role_access().await;
    assert_eq!(read["verbsError"], Value::Null, "{read}");
    assert_eq!(read["servers"], json!(["exa", "slack"]));
    assert_eq!(read["serversOff"], json!(["slack"]), "off in mcp.json");
    let verbs = read["verbs"].as_array().unwrap();
    assert_eq!(
        verbs
            .iter()
            .map(|v| v["role"].as_str().unwrap())
            .collect::<Vec<_>>(),
        Profile::ALL.map(Profile::name),
        "one entry per role"
    );
    let verbs_of = |role: &str| -> Vec<&str> {
        verbs.iter().find(|v| v["role"] == role).unwrap()["verbs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap())
            .collect()
    };
    assert!(verbs_of("worker").contains(&"merge_order"));
    assert!(verbs_of("worker").contains(&"subject_note"));
    assert!(
        !verbs_of("orchestrator").contains(&"merge_order"),
        "an orchestrator never orders"
    );
    assert!(!verbs_of("documentalist").contains(&"merge_order"));
    assert!(verbs_of("orchestrator").contains(&"merge_plan"));
    let summary = &verbs[1]["verbs"][0]["summary"];
    assert!(
        summary
            .as_str()
            .is_some_and(|s| !s.is_empty() && !s.contains('\n')),
        "one line: {summary}"
    );
    assert_eq!(
        read["sessions"],
        json!([
            {"name": "Lead", "role": "lead", "current": true},
            {"name": "Ann", "role": "worker", "current": true},
        ]),
        "Bob runs no agent: not listed"
    );

    a.set("sessions.mcp.lead", "exa").await;
    a.set("sessions.mcp.worker", "-exa").await;
    let read = a.role_access().await;
    assert_eq!(
        read["sessions"],
        json!([
            {"name": "Lead", "role": "lead", "current": false},
            {"name": "Ann", "role": "worker", "current": false},
        ]),
        "both started before the change"
    );

    let lead = overlay_for(&a.f.open_db(), &a.env, KEY, Profile::Lead).unwrap();
    let worker = overlay_for(&a.f.open_db(), &a.env, KEY, Profile::Worker).unwrap();
    a.runs("Lead", lead.as_slice());
    a.runs("Ann", worker.as_slice());
    let read = a.role_access().await;
    assert_eq!(
        read["sessions"],
        json!([
            {"name": "Lead", "role": "lead", "current": true},
            {"name": "Ann", "role": "worker", "current": true},
        ]),
        "restarted on the saved access"
    );
}

#[tokio::test]
async fn role_access_keeps_the_names_and_says_why_no_verb_is_listed_on_a_bad_vigie_setting() {
    let a = api(Setup::default());
    let agent = overlord_core::version::agent_dir(&a.env);
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp.json"),
        r#"{"mcpServers":{"exa":{"command":"x"}}}"#,
    )
    .unwrap();
    crate::config::daemon::DaemonFile::of(&a.env)
        .write(crate::vigie::config::ENABLED_SETTING, "maybe")
        .unwrap();

    let read = a.role_access().await;
    assert_eq!(read["servers"], json!(["exa"]));
    assert!(read["skills"].is_array(), "{read}");
    assert!(read["sessions"].is_array(), "{read}");
    assert_eq!(read["verbs"], json!([]));
    let error = read["verbsError"].as_str().unwrap_or_default();
    assert!(
        error.contains("vigie.enabled") && error.contains("maybe"),
        "says what could not be read: {read}"
    );
}

/// A row's own verb run for real when it is a prompt's: `prompt set` and `prompt unset` on the API's db.
#[derive(Default)]
struct PromptVerbs {
    db: OnceLock<Arc<Mutex<Db>>>,
}

impl std::fmt::Debug for PromptVerbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromptVerbs").finish_non_exhaustive()
    }
}

impl Verbs for PromptVerbs {
    fn run(&self, argv: &[String]) -> Result<Value, Error> {
        let db = self.db.get().unwrap().lock().unwrap();
        let at = |flag: &str| {
            argv.iter()
                .position(|w| w == flag)
                .map(|i| argv[i + 1].clone())
        };
        let id = at("--id").unwrap();
        match argv.get(1).map(String::as_str) {
            Some("set") => {
                let text = argv.iter().find_map(|w| w.strip_prefix("--text=")).unwrap();
                crate::prompts::set(&db, KEY, &id, text, 1.0)?;
            }
            Some("unset") => {
                crate::prompts::unset(&db, KEY, &id, 1.0)?;
            }
            other => panic!("not a prompt verb: {other:?}"),
        }
        Ok(Value::Null)
    }
}

#[tokio::test]
async fn fixing_or_reverting_a_refused_role_part_override_answers_its_row_though_the_row_is_gone() {
    let verbs = Arc::new(PromptVerbs::default());
    let a = api(Setup {
        verbs: Some(Arc::<PromptVerbs>::clone(&verbs)),
        ..Setup::default()
    });
    verbs.db.set(Arc::clone(&a.db)).unwrap();
    let broken = "[[rule]]\nid = \"only\"\ntext = '''\nRead this.\n</rule>\n'''\n";
    let refuse = || {
        a.f.open_db()
            .conn()
            .execute(
                "INSERT OR REPLACE INTO prompt_overrides (id, text, default_sha, set_ts) VALUES ('common', ?, 'stale', 0)",
                [broken],
            )
            .unwrap();
    };
    let path = format!("/settings/prompt.common?{}", p());
    let shipped = crate::prompts::def("common").unwrap().default;

    refuse();
    let fixed = a
        .call(Method::PUT, &path, Some(json!({ "value": shipped })), true)
        .await;
    assert_eq!(fixed.status, StatusCode::OK, "{}", fixed.text);
    assert_eq!(fixed.json()["value"], shipped);
    assert_eq!(fixed.json()["warning"], Value::Null);

    refuse();
    let reverted = a.call(Method::DELETE, &path, None, true).await;
    assert_eq!(reverted.status, StatusCode::OK, "{}", reverted.text);
    assert_eq!(reverted.json()["value"], shipped);
    assert_eq!(reverted.json()["prompt"]["overridden"], false);

    let left: i64 =
        a.f.open_db()
            .conn()
            .query_row("SELECT COUNT(*) FROM prompt_overrides", [], |r| r.get(0))
            .unwrap();
    assert_eq!(left, 0);
    let page = a.list().await;
    assert!(
        !page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "prompt.common"),
        "the row goes once its override is fixed"
    );
}
