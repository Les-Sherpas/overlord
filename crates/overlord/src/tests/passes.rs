//! The daemon's boot-loop passes over the light ticket model, ported from the TS swarm suites (reconcile, idle,
//! waits, alerts, checkout guard, PR facts) and the link reconcile pass: `reconcile` (nudge, stall, never started,
//! waits), `wake` (the idle session's nudge), `waits` (the release), `alert` (the main session told once per episode),
//! `guard` (the shared checkout), `prs` (a ticket's pull request) and `todos` (Vigie is told of the tickets its linked todos wait on that closed).

use crate::tests::notice_support::{Told, body, head};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::daemon::DaemonFile;
use crate::cron::index::SetEnabled;
use crate::daemon::boot::Pass;
use crate::idleness::gate::gate_all;
use crate::idleness::ladder::LadderOps;
use crate::merge::ci::slot_ci;
use crate::merge::pass::SlotsPass;
use crate::merge::slots::{Slot, SlotState, count_events, newest_slot_of_pr, slot_of_no};
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, PROGRAM, SessionHost, SessionPane};
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker};
use crate::store::sessions::{GONE_SECONDS, NewSession, add_worker, record_standing};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::alerts::{
    AlertKind, Fact, SubjectAlertKind, alert_pass, current_alerts, record_alert,
};
use crate::swarm::hooks::NoHooks;
use crate::swarm::idle::{Episodes, wake_all};
use crate::swarm::models::CatalogModels;
use crate::swarm::pr_facts::{PR_TTL_SECONDS, PrMemory, refresh_due_prs};
use crate::swarm::reconcile::{ReconcileOutcome, ReconcilePass, reconcile_all};
use crate::swarm::tickets::TicketHooks;
use crate::swarm::waits::{Released, WAIT_TTL_SECONDS, release_all};
use crate::vigie::config as vigie_config;
use crate::vigie::reconcile::LinksPass;
use overlord_core::exec::{Call, CallEnv, Exec, Ran};
use overlord_core::state::{StateDir, iso};
use overlord_core::{Clock, Error, FakeClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

mod callable;
mod land;
mod pass_wiring;
mod sequenced;
mod train_edge;
mod waits_declare;

const KEY: &str = "/test/passes";
const T0: f64 = 1_800_000_000.0;

/// The session host: one home per session, named after it, its agent child running and idle unless set otherwise.
#[derive(Debug, Default)]
struct Host {
    panes: Mutex<BTreeMap<String, SessionPane>>,
    log: Mutex<Vec<String>>,
    /// The session host does not answer `status`.
    down: Mutex<bool>,
}

impl Host {
    fn child(&self, name: &str) {
        self.panes.lock().unwrap().insert(
            name.to_owned(),
            SessionPane {
                pane_id: name.to_owned(),
                session: Some(PROGRAM.to_owned()),
                env_session: None,
                status: Some("idle".to_owned()),
                home_id: Some(name.to_owned()),
                cwd: None,
                node: None,
                failed: None,
            },
        );
    }

    fn set_status(&self, name: &str, status: &str) {
        if let Some(p) = self.panes.lock().unwrap().get_mut(name) {
            p.status = Some(status.to_owned());
        }
    }

    /// The session host stopped restarting `name`'s agent for `why`; `None`: it runs again.
    fn failed(&self, name: &str, why: Option<&str>) {
        if let Some(p) = self.panes.lock().unwrap().get_mut(name) {
            p.session = why.is_none().then(|| PROGRAM.to_owned());
            p.failed = why.map(str::to_owned);
        }
    }

    fn gone(&self, name: &str) {
        self.panes.lock().unwrap().remove(name);
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn unused<'a, T: Send + 'a>() -> BoxFuture<'a, T> {
    Box::pin(async { Err(Error::internal("not in this fake host")) })
}

impl SessionHost for Host {
    fn open_home<'a>(
        &'a self,
        _cwd: &'a str,
        _label: &'a str,
        _session: &'a str,
    ) -> BoxFuture<'a, Home> {
        unused()
    }
    fn start<'a>(&'a self, _pane: &'a str, _launch: &'a Launch) -> BoxFuture<'a, ()> {
        unused()
    }
    fn stop<'a>(&'a self, _pane: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn stop_for_relaunch<'a>(&'a self, _pane: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn prompt<'a>(&'a self, _pane: &'a str, _text: &'a str) -> BoxFuture<'a, ()> {
        unused()
    }
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let found = self.panes.lock().unwrap().get(pane).cloned();
        let down = *self.down.lock().unwrap();
        Box::pin(async move {
            if down {
                return Err(Error::Unavailable("session host unreachable".to_owned()));
            }
            Ok(found)
        })
    }
    fn session_path(&self, _pane: Option<&SessionPane>) -> Option<String> {
        None
    }
    fn foreground<'a>(&'a self, _pane: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        unused()
    }
    fn is_main<'a>(&'a self, _pane: &'a SessionPane) -> BoxFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        let homes = self
            .panes
            .lock()
            .unwrap()
            .keys()
            .map(|name| (name.clone(), name.clone()))
            .collect();
        Box::pin(async move { Ok(homes) })
    }
    fn switch_model<'a>(&'a self, _pane: &'a str, _want: &'a SessionModel) -> BoxFuture<'a, ()> {
        unused()
    }
    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.log.lock().unwrap().push(format!("fresh {pane}"));
        Box::pin(async move { Ok(format!("/s/{pane}.jsonl.fresh")) })
    }
}

/// `git` and `gh`: the first rule whose text the command line contains, else exit 1. Rules change between passes. A
/// batched read of pull requests (`merge::gh_batch`) no rule names is answered from the per-command rules, as GitHub
/// would answer both from the same pull requests: a pull request from `gh pr view <n> --repo <repo>`, a pending branch's
/// open one and a ticket branch's newest one from `gh pr list --repo <repo> --head <branch>` (none when no rule names
/// it), the open list from `gh pr list --repo <repo> --state open` (null when that rule fails), the repository's id from
/// a `repo-id <repo>` rule (absent when none answers).
#[derive(Debug, Default)]
struct Script {
    rules: Mutex<Vec<(String, Ran)>>,
    calls: Mutex<Vec<String>>,
    /// Each call's line and the `GH_TOKEN` it carried (none: the active `gh` account).
    tokens: Mutex<Vec<(String, Option<String>)>>,
}

impl Script {
    fn on(&self, contains: &str, ran: Ran) {
        let mut rules = self.rules.lock().unwrap();
        rules.retain(|(c, _)| c != contains);
        rules.insert(0, (contains.to_owned(), ran));
    }

    fn calls(&self, contains: &str) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.contains(contains))
            .cloned()
            .collect()
    }

    /// The `GH_TOKEN` of each call whose line contains `contains`, in order.
    fn tokens(&self, contains: &str) -> Vec<Option<String>> {
        self.tokens
            .lock()
            .unwrap()
            .iter()
            .filter(|(line, _)| line.contains(contains))
            .map(|(_, token)| token.clone())
            .collect()
    }

    /// The reply the first rule containing `line` gives, unrecorded; `None` when none does.
    fn answer(&self, line: &str) -> Option<Ran> {
        self.rules
            .lock()
            .unwrap()
            .iter()
            .find(|(c, _)| line.contains(c.as_str()))
            .map(|(_, ran)| ran.clone())
    }

    /// `gh_batch`'s query answered from the per-command rules: each `p<n>` from `gh pr view <n> --repo <repo>` (null
    /// when no rule answers it), each `b<i>` and `n<i>` from `gh pr list --repo <repo> --head <branch>`, `open` from
    /// `gh pr list --repo <repo> --state open`.
    fn batch_reply(&self, argv: &[String]) -> Ran {
        let arg = |name: &str| {
            argv.iter()
                .find_map(|a| a.strip_prefix(&format!("{name}=")))
                .unwrap_or_default()
                .to_owned()
        };
        let repo = format!("{}/{}", arg("owner"), arg("name"));
        let query = arg("query");
        let reply = |line: &str| {
            self.answer(line)
                .filter(|ran| ran.code == 0)
                .and_then(|ran| serde_json::from_str::<Value>(&ran.out).ok())
        };
        let mut repository = serde_json::Map::new();
        let numbers: Vec<i64> = query
            .match_indices("pullRequest(number: ")
            .map(|(at, found)| {
                query[at + found.len()..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap()
            })
            .collect();
        for n in numbers {
            let node = reply(&format!("gh pr view {n} --repo {repo} --json"))
                .map_or(Value::Null, |view| pr_node(view, Some(n)));
            repository.insert(format!("p{n}"), node);
        }
        for (prefix, full) in [("b", false), ("n", true)] {
            for i in 0.. {
                let branch = arg(&format!("{prefix}{i}"));
                if branch.is_empty() {
                    break;
                }
                let found = reply(&format!("gh pr list --repo {repo} --head {branch} "))
                    .and_then(|list| list.as_array().cloned())
                    .unwrap_or_default();
                let nodes: Vec<Value> = if full {
                    found
                        .into_iter()
                        .take(1)
                        .map(|v| pr_node(v, None))
                        .collect()
                } else {
                    found
                };
                repository.insert(format!("{prefix}{i}"), json!({ "nodes": nodes }));
            }
        }
        if query.contains(" open: pullRequests(") {
            let open = self
                .answer(&format!("gh pr list --repo {repo} --state open"))
                .filter(|ran| ran.code == 0)
                .map_or(Value::Null, |ran| {
                    let list: Vec<Value> = serde_json::from_str::<Value>(&ran.out)
                        .ok()
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|p| p.get("headRefName").is_some())
                        .collect();
                    json!({ "nodes": list })
                });
            repository.insert("open".to_owned(), open);
        }
        if let Some(id) = reply(&format!("repo-id {repo}")) {
            repository.insert("databaseId".to_owned(), id);
        }
        Ran::ok(json!({ "data": { "repository": repository, "rateLimit": { "cost": 1, "remaining": 4999 } } }).to_string())
    }
}

/// A `gh pr view`/`gh pr list` pull request as the batched query's `...F` fragment answers it, numbered `number` when
/// given; the fields a rule leaves out are empty.
fn pr_node(mut view: Value, number: Option<i64>) -> Value {
    let rollup = view
        .get("statusCheckRollup")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let files = view.get("files").cloned().unwrap_or_else(|| json!([]));
    if let Some(n) = number {
        view["number"] = json!(n);
    }
    for field in ["title", "headRefOid", "headRefName", "baseRefName"] {
        if view.get(field).is_none() {
            view[field] = json!("");
        }
    }
    view["files"] = json!({ "nodes": files });
    view["commits"] = json!({ "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": rollup } } } }] });
    view
}

impl Exec for Script {
    fn run(&self, call: &Call) -> Ran {
        let line = call.argv.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        let CallEnv::Add(vars) = &call.env;
        self.tokens
            .lock()
            .unwrap()
            .push((line.clone(), vars.get("GH_TOKEN").cloned()));
        // A file is served only by a rule naming `contents/`; any other is absent, as GitHub answers it (a broad rule
        // such as `gh api repos/<repo>` never answers for a file).
        if line.contains("/contents/") {
            let served = self
                .rules
                .lock()
                .unwrap()
                .iter()
                .find(|(c, _)| c.contains("contents/") && line.contains(c.as_str()))
                .map(|(_, ran)| ran.clone());
            return served.unwrap_or_else(|| Ran {
                code: 1,
                err: "gh: Not Found (HTTP 404)".to_owned(),
                ..Ran::default()
            });
        }
        if let Some(ran) = self.answer(&line) {
            return ran;
        }
        if line.starts_with("gh api graphql") && line.contains("repository(owner: $owner") {
            return self.batch_reply(&call.argv);
        }
        Ran::code(1)
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

/// The ladder's world: every call it makes is logged in order; the catalog it reads is set by the test.
#[derive(Debug, Default)]
struct Ladder {
    log: Mutex<Vec<String>>,
    catalog: Mutex<Vec<String>>,
    /// The host cannot compact.
    no_compact: Mutex<bool>,
    /// No notice reaches the session.
    no_tell: Mutex<bool>,
}

impl Ladder {
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn push(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
}

impl LadderOps for Ladder {
    fn compact<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, ()> {
        let refuse = *self.no_compact.lock().unwrap();
        Box::pin(async move {
            if refuse {
                return Err(Error::refused("this host cannot compact a session"));
            }
            self.push(format!("compact {pane}"));
            Ok(())
        })
    }
    fn restart<'a>(&'a self, _key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        self.push(format!("restart {name}"));
        Box::pin(async { Ok(()) })
    }
    fn tell<'a>(&'a self, session: &'a str, slug: &'a str, body: &'a str) -> BoxFuture<'a, ()> {
        let refuse = *self.no_tell.lock().unwrap();
        Box::pin(async move {
            if refuse {
                return Err(Error::refused("rpc Ann is not running"));
            }
            self.push(format!("tell {session} {slug}: {body}"));
            Ok(())
        })
    }
    fn catalog(&self) -> BoxFuture<'_, Vec<String>> {
        let catalog = self.catalog.lock().unwrap().clone();
        Box::pin(async move { Ok(catalog) })
    }
    fn move_to<'a>(&'a self, _key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()> {
        self.push(format!("move {name} {model}"));
        Box::pin(async { Ok(()) })
    }
}

struct Fx {
    world: World,
    clock: FakeClock,
    host: Arc<Host>,
    told: Arc<Told>,
    exec: Arc<Script>,
    ladder: Ladder,
    swarm: Swarm,
}

impl Fx {
    fn new() -> Fx {
        let world = World::new();
        let state = StateDir::resolve(&world.env).unwrap();
        std::fs::create_dir_all(state.path()).unwrap();
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("Lead"),
                home: Some("Lead"),
                name: Some("secret garden"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        crate::store::stored::store_value(&db, KEY, "merge.auto-merge", "yes", T0).unwrap();
        let clock = FakeClock::new(T0);
        let host = Arc::new(Host::default());
        let told = Arc::new(Told::default());
        let swarm = Swarm {
            db: Arc::new(Mutex::new(db)),
            host: Arc::<Host>::clone(&host),
            models: Arc::new(CatalogModels {
                env: world.env.clone(),
            }),
            clock: Arc::new(clock.clone()),
            env: world.env.clone(),
            notify: Arc::<Told>::clone(&told),
            random: Arc::new(|| 0.0),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(SetEnabled),
            hooks: Arc::new(NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fx {
            world,
            clock,
            host,
            told,
            exec: Arc::new(Script::default()),
            ladder: Ladder::default(),
            swarm,
        }
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.swarm.db()
    }

    fn sql(&self, sql: &str) {
        self.db().conn().execute_batch(sql).unwrap();
    }

    fn state(&self) -> PathBuf {
        StateDir::resolve(&self.world.env)
            .unwrap()
            .path()
            .to_path_buf()
    }

    /// Move the clock to `t` (never back).
    fn at(&self, t: f64) {
        let now = self.clock.now();
        assert!(t >= now, "the clock never goes back");
        self.clock.advance(Duration::from_secs_f64(t - now));
    }

    /// A session whose home is its name, its agent idle.
    fn session(&self, name: &str) {
        self.host.child(name);
        add_worker(
            &self.db(),
            KEY,
            NewSession {
                name,
                pane: Some(name),
                home: Some(name),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }

    fn ticket(&self, slug: &str, session: &str, at: f64, worktree: Option<&str>) {
        let title = format!("title {slug}");
        tickets::add(
            &self.db(),
            KEY,
            &NewTicket {
                slug,
                title: &title,
                session: Some(session),
                worktree,
                ..NewTicket::default()
            },
            at,
        )
        .unwrap();
    }

    fn exec(&self) -> Arc<dyn Exec> {
        Arc::<Script>::clone(&self.exec)
    }

    async fn reconcile(&self, t: f64) -> ReconcileOutcome {
        self.at(t);
        reconcile_all(&self.swarm).await.unwrap()
    }

    /// One reconcile round, then the end-of-turn gate, at `t`.
    async fn gate(&self, t: f64) {
        self.at(t);
        reconcile_all(&self.swarm).await.unwrap();
        gate_all(&self.swarm, &self.ladder, t).await;
    }

    /// The open cards of `slug`, as `<kind>/<name>`.
    fn cards(&self, slug: &str) -> Vec<String> {
        blockers::open_of(&self.db(), KEY, slug)
            .unwrap()
            .into_iter()
            .map(|c| format!("{}/{}", c.kind.as_str(), c.name))
            .collect()
    }

    /// The newest card `name` of `slug`, open or cleared.
    fn card(&self, slug: &str, name: &str) -> Option<BlockerRow> {
        let db = self.db();
        let id: i64 = db
            .conn()
            .query_row(
                "SELECT MAX(id) FROM blockers WHERE workspace=? AND slug=? AND name=?",
                [KEY, slug, name],
                |r| r.get(0),
            )
            .ok()?;
        blockers::get(&db, KEY, id).unwrap()
    }

    /// A wait card the session raised: a declared stop.
    fn declare_wait(&self, slug: &str) {
        blockers::raise(
            &self.db(),
            KEY,
            &NewBlocker {
                slug,
                kind: BlockerKind::Wait,
                name: "pr-checks-done",
                target: None,
                prose: "waits on its checks",
                detail: None,
                owner: None,
                raised_by: "Ann",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
    }
}

/// An empty list, shown whole on failure.
#[track_caller]
fn none<T: std::fmt::Debug + PartialEq>(items: &[T]) {
    assert_eq!(items, []);
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// reconcile

/// A ticket its session started: a pull request on record.
fn started(fx: &Fx, slug: &str) {
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
         VALUES ('{KEY}', '{slug}', 'o/{slug}', 7, 'open', 'branch', 0)"
    ));
}

/// A session whose agent wrote `file` last at `modified`, and the ticket `a` it holds: settled since then, its
/// ticket never given a pull request.
fn gate_fx(modified: f64) -> (Fx, PathBuf) {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    let file = fx.world.root().join("ann.jsonl");
    fx.db()
        .conn()
        .execute(
            "UPDATE sessions SET session_file=? WHERE workspace=? AND name='Ann'",
            rusqlite::params![file.to_string_lossy(), KEY],
        )
        .unwrap();
    stamp(&file, modified);
    (fx, file)
}

/// `file` written at `t`.
fn stamp(file: &Path, t: f64) {
    let handle = std::fs::File::options()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    handle
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs_f64(t))
        .unwrap();
}

/// An idle session holding a ticket it never declared on: nothing opens within the grace, one red card after it, and
/// the ladder's first rung runs at once: compact, relaunch, then the notice, in that order.
#[tokio::test]
async fn an_undeclared_stop_opens_one_card_after_the_grace_and_none_before_it() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.gate(T0 + 110.0).await;
    none(&fx.cards("a"));
    none(&fx.ladder.log());
    fx.gate(T0 + 130.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!((card.rung, card.raised_by.as_str()), (1, "overlord"));
    let log = fx.ladder.log();
    assert_eq!(log.len(), 3, "{log:?}");
    assert_eq!(log[0], "compact Ann");
    assert_eq!(log[1], "restart Ann");
    assert!(
        log[2].starts_with("tell Ann a: You stopped without a record."),
        "{}",
        log[2]
    );
    // The same stop is not stepped again, however many rounds see it.
    fx.gate(T0 + 190.0).await;
    fx.gate(T0 + 250.0).await;
    assert_eq!(fx.ladder.log().len(), 3);
    assert_eq!(fx.card("a", "undeclared-stop").unwrap().rung, 1);
}

#[tokio::test]
async fn a_declared_stop_opens_no_card() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.declare_wait("a");
    fx.gate(T0 + 400.0).await;
    assert_eq!(fx.cards("a"), ["wait/pr-checks-done"]);
    none(&fx.ladder.log());
}

#[tokio::test]
async fn a_ticket_whose_pull_requests_all_merged_is_a_done_not_an_undeclared_stop() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
         VALUES ('{KEY}', 'a', 'o/a', 7, 'merged', 'branch', 0)"
    ));
    fx.gate(T0 + 400.0).await;
    none(&fx.cards("a"));
}

#[tokio::test]
async fn a_working_session_or_one_that_never_started_its_ticket_is_never_gated() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.host.set_status("Ann", "working");
    fx.gate(T0 + 400.0).await;
    none(&fx.cards("a"));
    // Its newest write is older than the ticket: it never started it, which `no-turn` weighs.
    let (fx, _file) = gate_fx(T0 - 50.0);
    fx.gate(T0 + 400.0).await;
    none(&fx.cards("a"));
    none(&fx.ladder.log());
}

/// Each further undeclared stop of the session, one turn later, climbs one rung; the third tells the user; a
/// declaration ends the card.
#[tokio::test]
async fn each_new_undeclared_stop_climbs_one_rung_and_a_declaration_clears_the_card() {
    let (fx, file) = gate_fx(T0 + 100.0);
    *fx.ladder.catalog.lock().unwrap() =
        strings(&["p/deepseek-v3-flash", "p/deepseek-v4-flash", "p/other"]);
    fx.gate(T0 + 130.0).await;
    assert_eq!(fx.card("a", "undeclared-stop").unwrap().rung, 1);

    stamp(&file, T0 + 200.0);
    fx.gate(T0 + 230.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(card.rung, 2);
    // The rescue model gets the same notice, the turn rung 3 waits for.
    let log = fx.ladder.log();
    assert_eq!(log[log.len() - 2], "move Ann p/deepseek-v4-flash");
    assert!(log[log.len() - 1].starts_with("tell Ann a: You stopped without a record."));
    let over = crate::store::overrides::override_of(&fx.db(), KEY, "Ann")
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            over.model.as_str(),
            over.reason.as_str(),
            over.slug.as_deref()
        ),
        ("p/deepseek-v4-flash", "idleness rescue", Some("a"))
    );

    stamp(&file, T0 + 300.0);
    fx.gate(T0 + 330.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(card.rung, 3);
    assert!(card.detail.as_deref().unwrap().contains("told the user"));
    let alerts = crate::store::host_alerts::live(&fx.db(), T0 + 330.0).unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(
        alerts[0].what,
        format!("Ann on a stopped 3 times without a record: B{}", card.id)
    );
    // The ladder ends at three: a fourth stop steps nothing.
    let calls = fx.ladder.log().len();
    stamp(&file, T0 + 400.0);
    fx.gate(T0 + 430.0).await;
    assert_eq!(fx.ladder.log().len(), calls);

    fx.declare_wait("a");
    fx.gate(T0 + 460.0).await;
    assert_eq!(fx.cards("a"), ["wait/pr-checks-done"]);
    // The card is gone, and so is the host alert that named it.
    none(&crate::store::host_alerts::live(&fx.db(), T0 + 460.0).unwrap());
    assert_eq!(
        fx.card("a", "undeclared-stop")
            .unwrap()
            .cleared_by
            .as_deref(),
        Some("overlord")
    );
}

#[tokio::test]
async fn rung_two_with_no_rescue_model_goes_straight_to_telling_the_user() {
    let (fx, file) = gate_fx(T0 + 100.0);
    *fx.ladder.catalog.lock().unwrap() = strings(&["p/claude-sonnet"]);
    fx.gate(T0 + 130.0).await;
    stamp(&file, T0 + 200.0);
    fx.gate(T0 + 230.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(card.rung, 3);
    assert!(
        card.detail
            .as_deref()
            .unwrap()
            .contains("no rescue model in the live catalog; told the user")
    );
    assert!(!fx.ladder.log().iter().any(|l| l.starts_with("move ")));
    assert_eq!(
        crate::store::overrides::override_of(&fx.db(), KEY, "Ann").unwrap(),
        None
    );
}

/// A notice that reaches nobody provokes no turn, so no rung waits for one: the ladder goes on at once and tells the
/// user.
#[tokio::test]
async fn a_session_no_notice_reaches_climbs_the_ladder_at_once() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    *fx.ladder.no_tell.lock().unwrap() = true;
    *fx.ladder.catalog.lock().unwrap() = strings(&["p/deepseek-v4-flash"]);
    fx.gate(T0 + 130.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(card.rung, 3);
    assert_eq!(
        fx.ladder.log(),
        ["compact Ann", "restart Ann", "move Ann p/deepseek-v4-flash"]
    );
    assert_eq!(
        crate::store::host_alerts::live(&fx.db(), T0 + 130.0)
            .unwrap()
            .len(),
        1
    );
}

/// A card the main session clears stays cleared for the stop it covered; only a later undeclared stop opens a new one.
#[tokio::test]
async fn a_card_the_main_session_clears_is_not_reopened_for_the_same_stop() {
    let (fx, file) = gate_fx(T0 + 100.0);
    fx.gate(T0 + 130.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    blockers::clear(&fx.db(), KEY, card.id, "Main", "nothing to do", T0 + 140.0).unwrap();
    fx.gate(T0 + 200.0).await;
    none(&fx.cards("a"));
    assert_eq!(fx.ladder.log().len(), 3);

    stamp(&file, T0 + 300.0);
    fx.gate(T0 + 330.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    assert_eq!(fx.card("a", "undeclared-stop").unwrap().rung, 1);
}

/// A head ticket counts from when it started on its session, not from its creation: a queued ticket that only just
/// became the head, still waiting for its start, is never gated on the turns its session took on the ticket before it.
#[tokio::test]
async fn a_ticket_just_taken_from_the_queue_is_not_gated_on_the_previous_tickets_turns() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.ticket("b", "Ann", T0 + 10.0, None);
    tickets::close(&fx.db(), KEY, "a", "Lead", "closed by Lead", T0 + 150.0).unwrap();
    fx.sql(&format!(
        "UPDATE subjects SET pending_brief='brief', started_ts=NULL WHERE workspace='{KEY}' AND slug='b'"
    ));
    fx.gate(T0 + 400.0).await;
    none(&fx.cards("b"));
    // Started after the session's last write: still no turn on it.
    fx.sql(&format!(
        "UPDATE subjects SET pending_brief=NULL, started_ts={} WHERE workspace='{KEY}' AND slug='b'",
        T0 + 450.0
    ));
    fx.gate(T0 + 500.0).await;
    none(&fx.cards("b"));
    none(&fx.ladder.log());
}

#[tokio::test]
async fn a_host_that_cannot_compact_only_relaunches() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    *fx.ladder.no_compact.lock().unwrap() = true;
    fx.gate(T0 + 130.0).await;
    let log = fx.ladder.log();
    assert!(log[0] == "restart Ann" && log.len() == 2, "{log:?}");
}

/// A ready or called slot waits on its review, its call and overlord's land, others' work: its idle session opens no card
/// (the slot is a derived wait).
#[tokio::test]
async fn an_idle_session_on_a_ready_or_called_slot_opens_no_card() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES ('{KEY}', 1, 'o/r', 'main', 7, 'a', 'Ann', 'h', 'ready', {T0}, {T0})"
    ));
    fx.gate(T0 + 5000.0).await;
    none(&fx.cards("a"));
    none(&fx.told.sent());

    fx.sql(&format!(
        "UPDATE merge_slot SET state='called' WHERE workspace='{KEY}' AND slot_no=1"
    ));
    fx.gate(T0 + 10000.0).await;
    none(&fx.cards("a"));
    none(&fx.ladder.log());
}

/// A held ticket the session host stopped restarting has a red `host-failed` card, gone once the agent runs again.
#[tokio::test]
async fn a_session_the_host_stopped_restarting_has_a_host_failed_card_until_it_runs_again() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    let why = "exited 1, 8 times in a row, never ready for 60 s";
    fx.host.failed("Ann", Some(why));
    let out = fx.reconcile(T0 + 100.0).await;
    assert_eq!(out.opened, strings(&["a:host-failed"]));
    assert_eq!(fx.cards("a"), ["broken-infra/host-failed"]);
    assert_eq!(
        fx.card("a", "host-failed").unwrap().detail.as_deref(),
        Some(why)
    );
    none(&fx.reconcile(T0 + 160.0).await.opened);
    fx.host.failed("Ann", None);
    let out = fx.reconcile(T0 + 220.0).await;
    assert_eq!(out.cleared, strings(&["a:host-failed"]));
    none(&fx.cards("a"));
}

/// A session whose agent the session host stopped restarting is told to the main session once, not every minute; a
/// running one never; one restarted that fails anew is told again.
#[tokio::test]
async fn a_session_the_host_stopped_restarting_is_told_to_the_main_session_once() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.session("Bob");
    let why = "exited 1, 8 times in a row, never ready for 60 s";
    fx.host.failed("Ann", Some(why));
    let mut pass = ReconcilePass::new(fx.exec());
    for t in [100.0, 160.0, 220.0] {
        fx.at(T0 + t);
        pass.run(&fx.swarm).await.unwrap();
    }
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Lead");
    assert_eq!(
        head(&sent[0]),
        "[session-liveness] Ann's agent keeps dying: not restarted"
    );
    assert!(body(&sent[0]).contains(why), "{}", body(&sent[0]));
    assert!(body(&sent[0]).contains("session_restart"));

    fx.host.failed("Ann", None);
    fx.at(T0 + 280.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(fx.told.sent().len(), 1);
    fx.host.failed("Ann", Some(why));
    fx.at(T0 + 340.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(fx.told.sent().len(), 2);
}

/// The main session cannot read its own failure: it is tried once, never retried nor logged every minute, and the
/// panel's banner says it while it lasts, gone once the session runs again.
#[tokio::test]
async fn a_failed_main_session_is_tried_once_and_shown_on_the_panel_until_it_runs_again() {
    let fx = Fx::new();
    fx.host.child("Lead");
    let why = "exited 1, 8 times in a row, never ready for 60 s";
    fx.host.failed("Lead", Some(why));
    fx.told.refuse(Some("Lead is not running"));
    let mut pass = ReconcilePass::new(fx.exec());
    for t in [100.0, 160.0, 220.0] {
        fx.at(T0 + t);
        pass.run(&fx.swarm).await.unwrap();
    }
    assert_eq!(
        *fx.told.tries.lock().unwrap(),
        1,
        "tried once, not every pass"
    );
    let alerts = crate::store::host_alerts::live(&fx.db(), T0 + 220.0).unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(
        alerts[0].what,
        format!("Lead, the main session of {KEY}, is not restarted")
    );
    assert!(alerts[0].why.contains(why), "{}", alerts[0].why);
    assert!(
        alerts[0].why.contains("overlord restart"),
        "{}",
        alerts[0].why
    );
    assert_eq!(alerts[0].since, T0 + 100.0, "one episode, renewed");
    // Renewed each pass: it outlives a pass's gap, and lapses a few rounds after overlordd stops renewing it.
    assert_eq!(alerts[0].expires, Some(T0 + 220.0 + 180.0));

    fx.host.failed("Lead", None);
    fx.at(T0 + 280.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        crate::store::host_alerts::live(&fx.db(), T0 + 280.0).unwrap(),
        []
    );
    // Failed anew: a new episode, tried once more.
    fx.host.failed("Lead", Some(why));
    fx.at(T0 + 340.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(*fx.told.tries.lock().unwrap(), 2);
    let alerts = crate::store::host_alerts::live(&fx.db(), T0 + 340.0).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].since, T0 + 340.0);
}

#[tokio::test]
async fn a_working_session_opens_no_card() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    fx.host.set_status("Ann", "working");
    let out = fx.reconcile(T0 + 5000.0).await;
    none(&out.opened);
    none(&fx.told.sent());
}

/// An idle session on a started ticket weighs nothing but the gate: no nudge is sent however long it sits.
#[tokio::test]
async fn an_idle_session_is_never_nudged() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    for t in [100.0, 200.0, 1300.0] {
        let out = fx.reconcile(T0 + t).await;
        assert_eq!(out.live, strings(&["a"]));
        none(&out.opened);
    }
    none(&fx.told.sent());
}

#[tokio::test]
async fn a_session_host_restart_moves_nothing_and_a_pane_gone_a_minute_is_gone() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    fx.host.gone("Ann");
    let out = fx.reconcile(T0 + 1300.0).await;
    assert!(out.opened.is_empty() && out.live.is_empty());
    let out = fx.reconcile(T0 + 1300.0 + GONE_SECONDS).await;
    assert!(
        out.opened.is_empty(),
        "the alert pass's pane-gone card, not this pass's"
    );
}

/// A held, started ticket whose session writes `file`, last modified at `modified`.
fn session_file_fx(modified: f64) -> Fx {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    let file = fx.world.root().join("ann.jsonl");
    let handle = std::fs::File::create(&file).unwrap();
    handle
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs_f64(modified))
        .unwrap();
    fx.db()
        .conn()
        .execute(
            "UPDATE sessions SET session_file=? WHERE workspace=? AND name='Ann'",
            rusqlite::params![file.to_string_lossy(), KEY],
        )
        .unwrap();
    fx
}

#[tokio::test]
async fn a_session_file_written_recently_has_its_activity_recorded() {
    let fx = session_file_fx(T0 + 1250.0);
    let out = fx.reconcile(T0 + 1300.0).await;
    assert!(out.opened.is_empty(), "{out:?}");
    let recorded: f64 = fx
        .db()
        .conn()
        .query_row(
            "SELECT last_activity_ts FROM sessions WHERE workspace=? AND name='Ann'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(recorded, T0 + 1250.0);
}

#[tokio::test]
async fn a_standing_role_that_works_has_its_activity_recorded_like_a_worker() {
    let fx = Fx::new();
    for (name, profile, instance) in [
        ("Orca", Profile::Orchestrator, None),
        ("Rev", Profile::Reviewer, Some("1")),
    ] {
        fx.host.child(name);
        fx.host.set_status(name, "working");
        let db = fx.db();
        db.tx(|conn| {
            record_standing(
                conn,
                KEY,
                profile,
                instance,
                &NewSession {
                    name,
                    profile: Some(profile),
                    instance,
                    pane: Some(name),
                    home: Some(name),
                    ..NewSession::default()
                },
                T0,
            )
        })
        .unwrap();
    }
    fx.reconcile(T0 + 100.0).await;
    for name in ["Orca", "Rev"] {
        let (joined, active): (Option<f64>, Option<f64>) = fx
            .db()
            .conn()
            .query_row(
                "SELECT joined_ts, last_activity_ts FROM sessions WHERE workspace=? AND name=?",
                [KEY, name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((joined, active), (Some(T0), Some(T0 + 100.0)), "{name}");
    }
}

#[tokio::test]
async fn a_ticket_never_started_has_a_no_turn_card_from_ten_minutes_until_a_turn_clears_it() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    none(&fx.reconcile(T0 + 300.0).await.opened);
    assert_eq!(
        fx.reconcile(T0 + 600.0).await.opened,
        strings(&["a:no-turn"])
    );
    assert_eq!(fx.cards("a"), ["broken-infra/no-turn"]);
    assert_eq!(
        fx.card("a", "no-turn").unwrap().detail.unwrap(),
        format!(
            "assigned {}; pane Ann idle; no turn on record",
            iso(Some(T0)).unwrap()
        )
    );
    none(&fx.reconcile(T0 + 1800.0).await.opened);
    fx.host.set_status("Ann", "working");
    let out = fx.reconcile(T0 + 1900.0).await;
    assert_eq!(out.cleared, strings(&["a:no-turn"]));
    assert_eq!(
        fx.card("a", "no-turn").unwrap().cleared_by.as_deref(),
        Some("overlord")
    );
    assert!(
        fx.told.sent().is_empty(),
        "an unstarted ticket is the idle wake's"
    );
}

#[tokio::test]
async fn a_queued_ticket_never_gets_a_no_turn_card() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    fx.ticket("b", "Ann", T0 + 1.0, None);
    fx.reconcile(T0 + 1800.0).await;
    assert_eq!(fx.cards("a"), ["broken-infra/no-turn"]);
    none(&fx.cards("b"));
}

#[tokio::test]
async fn a_session_idle_since_its_wake_has_a_lost_wake_card_and_its_turn_clears_it() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    fx.sql(&format!(
        "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts, held_ts, released_ts, woken_ts)
         VALUES ('{KEY}','a','Ann','merged','{PR}',{T0},{r},{r},{r})",
        r = T0 + 100.0
    ));
    // The wake restarts the idle clock: a fresh wake is not a lost one at once.
    none(&fx.reconcile(T0 + 200.0).await.opened);
    let out = fx.reconcile(T0 + 280.0).await;
    assert_eq!(out.opened, strings(&["a:lost-wake"]));
    assert_eq!(fx.cards("a"), ["broken-agent/lost-wake"]);
    fx.host.set_status("Ann", "working");
    let out = fx.reconcile(T0 + 300.0).await;
    assert_eq!(out.cleared, strings(&["a:lost-wake"]));
}

#[tokio::test]
async fn a_card_or_link_that_woke_its_holder_who_took_no_turn_is_a_lost_wake_too() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    fx.declare_wait("a");
    let id = fx.card("a", "pr-checks-done").unwrap().id;
    blockers::clear(&fx.db(), KEY, id, "overlord", "passed", T0 + 100.0).unwrap();
    blockers::mark_woken(&fx.db(), KEY, id, T0 + 100.0).unwrap();
    none(&fx.reconcile(T0 + 200.0).await.opened);
    assert_eq!(
        fx.reconcile(T0 + 280.0).await.opened,
        strings(&["a:lost-wake"])
    );
}

#[tokio::test]
async fn only_the_head_is_held_and_a_closed_ticket_clears_the_cards_overlord_opened() {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    fx.ticket("b", "Ann", T0 + 1.0, None);
    started(&fx, "a");
    started(&fx, "b");
    let out = fx.reconcile(T0 + 1300.0).await;
    assert_eq!(out.live, strings(&["a"]));
    crate::idleness::records::open_broken(
        &fx.db(),
        KEY,
        "a",
        BlockerKind::BrokenAgent,
        "undeclared-stop",
        "Ann stopped",
        None,
        T0 + 1305.0,
    )
    .unwrap();
    tickets::close(&fx.db(), KEY, "a", "Lead", "closed by Lead", T0 + 1310.0).unwrap();
    let out = fx.reconcile(T0 + 1400.0).await;
    assert_eq!(out.cleared, strings(&["a:undeclared-stop"]));
    none(&fx.cards("a"));
    assert_eq!(
        fx.card("a", "undeclared-stop").unwrap().outcome.as_deref(),
        Some("closed")
    );
    assert_eq!(out.live, strings(&["b"]));
}

// ---------------------------------------------------------------------------------------------------------------
// wake

async fn wake(fx: &Fx, episodes: &mut Episodes) -> Vec<String> {
    wake_all(&fx.swarm, episodes).await.unwrap()
}

#[tokio::test]
async fn an_idle_session_is_woken_about_its_unstarted_ticket_once_per_idle_episode() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, Some("/wt/alpha"));
    assert_eq!(wake(&fx, &mut episodes).await, strings(&["alpha"]));
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(head(&sent[0]), "[alpha] title alpha");
    assert_eq!(sent[0].0, "Ann");
    assert!(body(&sent[0]).contains("`alpha`"));
    assert!(body(&sent[0]).contains("/wt/alpha"));
    assert!(body(&sent[0]).ends_with("Overlord reads when it is done."));
    none(&wake(&fx, &mut episodes).await);
    fx.host.set_status("Ann", "working");
    none(&wake(&fx, &mut episodes).await);
    fx.host.set_status("Ann", "idle");
    assert_eq!(wake(&fx, &mut episodes).await, strings(&["alpha"]));
}

#[tokio::test]
async fn a_session_host_that_does_not_answer_once_never_starts_a_second_idle_episode() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, None);
    assert_eq!(wake(&fx, &mut episodes).await, strings(&["alpha"]));
    *fx.host.down.lock().unwrap() = true;
    none(&wake(&fx, &mut episodes).await);
    *fx.host.down.lock().unwrap() = false;
    none(&wake(&fx, &mut episodes).await);
    assert_eq!(fx.host.log(), strings(&["fresh Ann"]));
    assert_eq!(fx.told.sent().len(), 1);
}

#[tokio::test]
async fn a_mid_turn_session_or_a_started_ticket_is_never_woken() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, None);
    fx.host.set_status("Ann", "working");
    none(&wake(&fx, &mut episodes).await);
    fx.host.set_status("Ann", "idle");
    started(&fx, "alpha");
    none(&wake(&fx, &mut episodes).await);
    none(&fx.told.sent());
}

#[tokio::test]
async fn a_ticket_waiting_on_its_start_is_never_woken_nor_rolled() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, Some("/wt/alpha"));
    fx.sql(&format!(
        "UPDATE subjects SET pending_brief='[alpha] go' WHERE workspace='{KEY}' AND slug='alpha'"
    ));
    none(&wake(&fx, &mut episodes).await);
    none(&fx.told.sent());
    none(&fx.host.log());
}

#[tokio::test]
async fn only_the_head_ticket_is_woken() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("beta", "Ann", T0, None);
    fx.ticket("alpha", "Ann", T0 + 10.0, None);
    assert_eq!(wake(&fx, &mut episodes).await, strings(&["beta"]));
    let sent = fx.told.sent();
    assert_eq!(head(&sent[0]), "[beta] title beta");
    // Holding another open ticket, the session keeps its session.
    none(&fx.host.log());
}

#[tokio::test]
async fn a_home_running_no_agent_or_gone_wakes_nothing() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, None);
    fx.host
        .panes
        .lock()
        .unwrap()
        .get_mut("Ann")
        .unwrap()
        .session = None;
    none(&wake(&fx, &mut episodes).await);
    fx.host.gone("Ann");
    none(&wake(&fx, &mut episodes).await);
    none(&fx.told.sent());
}

#[tokio::test]
async fn a_session_between_tickets_is_rolled_onto_a_fresh_session_once_per_episode() {
    let fx = Fx::new();
    let mut episodes = Episodes::new();
    fx.session("Ann");
    fx.ticket("alpha", "Ann", T0, None);
    fx.told.fail_next("rpc Ann is not running");
    none(&wake(&fx, &mut episodes).await);
    assert_eq!(wake(&fx, &mut episodes).await, strings(&["alpha"]));
    assert_eq!(fx.host.log(), strings(&["fresh Ann"]));
    assert_eq!(*fx.told.tries.lock().unwrap(), 2);
}

// ---------------------------------------------------------------------------------------------------------------
// waits

const PR: &str = "https://github.com/o/r/pull/7";
const PR_8: &str = "https://github.com/o/r/pull/8";
const MERGE: &str = "67516a8e0af64fcc0a1a78a409b75494e8ee1abc";

fn pr_json(state: &str) -> String {
    json!({
        "number": 7,
        "url": PR,
        "state": state,
        "mergeCommit": if state == "MERGED" { json!({ "oid": MERGE }) } else { Value::Null },
        "headRefOid": "4b3097f0",
        "statusCheckRollup": [],
    })
    .to_string()
}

fn wait_on(fx: &Fx, slug: &str, kind: &str, target: &str) {
    fx.db()
        .conn()
        .execute(
            "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?,?,'Ann',?,?,?)",
            rusqlite::params![KEY, slug, kind, target, T0],
        )
        .unwrap();
}

async fn release(fx: &Fx, t: f64) -> Released {
    fx.at(t);
    release_all(&fx.swarm, &fx.exec()).await.unwrap()
}

fn waits_fx() -> Fx {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    fx
}

#[tokio::test]
async fn a_merged_pull_request_releases_the_wait_naming_its_merge_commit_and_never_twice() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    let out = release(&fx, T0 + 10.0).await;
    assert_eq!(out.released, strings(&["a"]));
    assert_eq!(out.woken, strings(&["a"]));
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(head(&sent[0]), "[a] title a");
    assert!(body(&sent[0]).contains("- o/r#7 merged (67516a8)"));
    assert_eq!(release(&fx, T0 + 100.0).await, Released::default());
    assert_eq!(fx.exec.calls("gh pr view").len(), 1);
}

#[tokio::test]
async fn a_pull_request_closed_without_merge_releases_saying_so() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("CLOSED")));
    assert_eq!(release(&fx, T0 + 10.0).await.released, strings(&["a"]));
    assert!(body(&fx.told.sent()[0]).contains("- o/r#7 closed without merge"));
}

#[tokio::test]
async fn every_fact_must_hold_then_one_notice_lists_them_all() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    wait_on(&fx, "a", "merged", PR_8);
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    fx.exec.on("pull/8", Ran::ok(pr_json("OPEN")));
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    fx.exec.on("pull/8", Ran::ok(pr_json("MERGED")));
    let out = release(&fx, T0 + 10.0 + WAIT_TTL_SECONDS).await;
    assert_eq!(out.woken, strings(&["a"]));
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1);
    let text = body(&sent[0]);
    assert!(text.contains("- o/r#7 merged (67516a8)"));
    assert!(text.contains("- o/r#8 merged (67516a8)"));
}

#[tokio::test]
async fn a_wait_on_the_main_session_is_never_probed_and_holds_its_set_until_answered() {
    let fx = waits_fx();
    wait_on(&fx, "a", "main", "");
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    assert_eq!(fx.exec.calls("gh pr view").len(), 1);
    fx.db()
        .conn()
        .execute(
            "UPDATE waits SET held_ts=?, evidence='Lead answered' WHERE kind='main'",
            [T0 + 20.0],
        )
        .unwrap();
    let out = release(&fx, T0 + 30.0).await;
    assert_eq!(out.woken, strings(&["a"]));
    let sent = fx.told.sent();
    let text = body(&sent[0]);
    assert!(text.contains("- Lead answered"), "{text}");
    assert!(text.contains("- o/r#7 merged (67516a8)"), "{text}");
}

#[tokio::test]
async fn a_wait_on_a_node_is_never_probed_and_releases_once_the_nodes_pass_holds_it() {
    let fx = waits_fx();
    wait_on(&fx, "a", "node", "laptop-work-fpwffdbk");
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    assert_eq!(fx.exec.calls("gh").len(), 0, "a node fact is never probed");
    let held = crate::node::offline::hold_node_waits(&fx.db(), T0 + 20.0, |node, session| {
        node == "laptop-work-fpwffdbk" && session == "Ann"
    })
    .unwrap();
    assert_eq!(held, strings(&["a"]));
    let out = release(&fx, T0 + 30.0).await;
    assert_eq!(out.woken, strings(&["a"]));
    let sent = fx.told.sent();
    let text = body(&sent[0]);
    assert!(
        text.contains("- node laptop-work-fpwffdbk is back"),
        "{text}"
    );
}

#[tokio::test]
async fn a_pull_request_is_read_at_most_once_per_ttl() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("OPEN")));
    release(&fx, T0).await;
    release(&fx, T0 + 30.0).await;
    assert_eq!(fx.exec.calls("gh pr view").len(), 1);
    release(&fx, T0 + WAIT_TTL_SECONDS + 1.0).await;
    assert_eq!(fx.exec.calls("gh pr view").len(), 2);
}

#[tokio::test]
async fn a_release_whose_notice_failed_is_told_on_the_next_pass() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    fx.told.fail_next("HTTP 502");
    let out = release(&fx, T0 + 10.0).await;
    assert_eq!(out.released, strings(&["a"]));
    none(&out.woken);
    let out = release(&fx, T0 + 20.0).await;
    none(&out.released);
    assert_eq!(out.woken, strings(&["a"]));
    assert_eq!(fx.told.sent().len(), 1);
}

#[tokio::test]
async fn the_waits_of_a_ticket_another_session_holds_or_closed_are_dropped() {
    let fx = waits_fx();
    fx.session("Bob");
    fx.ticket("b", "Ann", T0, None);
    wait_on(&fx, "a", "merged", PR);
    wait_on(&fx, "b", "merged", PR);
    tickets::assign(&fx.db(), KEY, "a", "Bob", T0 + 1.0).unwrap();
    tickets::close(&fx.db(), KEY, "b", "Lead", "closed by Lead", T0 + 1.0).unwrap();
    release(&fx, T0 + 10.0).await;
    let left: i64 = fx
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM waits", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_sha_is_released_once_the_installed_release_holds_it() {
    let mut fx = waits_fx();
    let pin = fx.world.root().join("version.json");
    std::fs::write(
        &pin,
        json!({ "version": "0.4.0", "tag": "v0.4.0", "commit": MERGE }).to_string(),
    )
    .unwrap();
    fx.swarm.env = fx
        .world
        .env
        .clone()
        .with("OVERLORD_VERSION_FILE", pin.to_string_lossy());
    wait_on(&fx, "a", "live", "abcdef1234");
    // GitHub is read as gh's one working account; it says what the commit changes, then whether the install holds it.
    fx.exec.on(
        "gh auth status",
        Ran::ok(r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#),
    );
    fx.exec.on("gh auth token", Ran::ok("tok\n"));
    fx.exec.on(
        "commits/abcdef1234 --jq [.files[].filename]",
        Ran::ok(r#"["src/a.ts"]"#),
    );
    fx.exec.on("compare/abcdef1234...", Ran::ok("behind\n"));
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    fx.exec.on("compare/abcdef1234...", Ran::ok("ahead\n"));
    release(&fx, T0 + 30.0).await;
    assert_eq!(
        fx.exec.calls("commits/abcdef1234").len(),
        1,
        "a sha is read once per ttl too"
    );
    let out = release(&fx, T0 + 10.0 + WAIT_TTL_SECONDS).await;
    assert_eq!(out.woken, strings(&["a"]));
    assert!(body(&fx.told.sent()[0]).contains("- abcdef1 runs where it ships"));
}

/// `pr_json` for the pull request `url`, merged at [`MERGE`].
fn merged_json(url: &str) -> String {
    json!({
        "number": 9,
        "url": url,
        "state": "MERGED",
        "mergeCommit": { "oid": MERGE },
        "headRefOid": "4b3097f0",
        "statusCheckRollup": [],
    })
    .to_string()
}

#[tokio::test]
async fn a_live_wait_on_another_repositorys_pull_request_is_released_at_its_merge() {
    let fx = waits_fx();
    wait_on(&fx, "a", "live", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("OPEN")));
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    let out = release(&fx, T0 + 10.0 + WAIT_TTL_SECONDS).await;
    assert_eq!(out.woken, strings(&["a"]));
    assert!(body(&fx.told.sent()[0]).contains("- o/r#7 (67516a8) runs where it ships"));
    none(&fx.exec.calls("commits/"));
}

#[tokio::test]
async fn a_live_wait_on_an_overlord_pull_request_holds_until_the_installed_release_has_its_merge_commit()
 {
    let mut fx = waits_fx();
    let pin = fx.world.root().join("version.json");
    std::fs::write(
        &pin,
        json!({ "version": "0.4.0", "tag": "v0.4.0", "commit": "f00dfeed" }).to_string(),
    )
    .unwrap();
    fx.swarm.env = fx
        .world
        .env
        .clone()
        .with("OVERLORD_VERSION_FILE", pin.to_string_lossy());
    let own = "https://github.com/LES-Sherpas/Overlord/pull/9";
    wait_on(&fx, "a", "live", own);
    fx.exec.on(
        "gh auth status",
        Ran::ok(r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#),
    );
    fx.exec.on("gh auth token", Ran::ok("tok\n"));
    fx.exec.on("gh pr view", Ran::ok(merged_json(own)));
    fx.exec.on(
        &format!("commits/{MERGE} --jq [.files[].filename]"),
        Ran::ok(r#"["src/a.ts"]"#),
    );
    fx.exec
        .on(&format!("compare/{MERGE}..."), Ran::ok("behind\n"));
    assert_eq!(release(&fx, T0 + 10.0).await, Released::default());
    fx.exec
        .on(&format!("compare/{MERGE}..."), Ran::ok("ahead\n"));
    let out = release(&fx, T0 + 10.0 + WAIT_TTL_SECONDS).await;
    assert_eq!(out.woken, strings(&["a"]));
    assert!(
        body(&fx.told.sent()[0]).contains("- LES-Sherpas/Overlord#9 (67516a8) runs where it ships")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// alert

/// One alert pass at `t`.
async fn alert(fx: &Fx, t: f64) {
    fx.at(t);
    alert_pass(&fx.swarm, &fx.state()).await.unwrap();
}

fn alert_fx() -> Fx {
    let fx = Fx::new();
    fx.session("Ann");
    fx
}

#[tokio::test]
async fn the_live_provider_incidents_head_the_alerts_newest_first_and_a_cleared_one_is_not_one() {
    let fx = alert_fx();
    for (session, model, error, since, cleared) in [
        (
            "Ann",
            Some("anthropic/claude-opus-5-5"),
            "529 Overloaded",
            T0 - 600.0,
            None,
        ),
        ("Bob", None, "502 Provider returned error", T0 - 300.0, None),
        (
            "Cat",
            Some("openai/gpt-6"),
            "quota",
            T0 - 900.0,
            Some(T0 - 100.0),
        ),
    ] {
        fx.db()
            .conn()
            .execute(
                "INSERT INTO supervisor_incidents (workspace, session, profile, model, error, retries, since_ts, cleared_ts)
                 VALUES (?,?,'worker',?,?,0,?,?)",
                rusqlite::params![KEY, session, model, error, since, cleared],
            )
            .unwrap();
    }
    let alerts = current_alerts(&fx.swarm, KEY, T0, false).await.unwrap();
    let seen: Vec<_> = alerts
        .iter()
        .map(|a| {
            (
                a.key.clone(),
                a.kind,
                a.what.clone(),
                a.why.clone(),
                a.session.clone(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                format!("incident:Bob:{}", iso(Some(T0 - 300.0)).unwrap()),
                AlertKind::Incident,
                "Bob stuck on its model".to_owned(),
                "502 Provider returned error since 08:55".to_owned(),
                Some("Bob".to_owned()),
            ),
            (
                format!("incident:Ann:{}", iso(Some(T0 - 600.0)).unwrap()),
                AlertKind::Incident,
                "Ann stuck on anthropic/claude-opus-5-5".to_owned(),
                "529 Overloaded since 08:50".to_owned(),
                Some("Ann".to_owned()),
            ),
        ]
    );
}

#[tokio::test]
async fn a_pane_gone_a_minute_is_told_once_and_nothing_when_it_returns() {
    let fx = alert_fx();
    alert(&fx, T0).await;
    none(&fx.told.sent());
    fx.host.gone("Ann");
    alert(&fx, T0 + 60.0).await;
    assert!(
        fx.told.sent().is_empty(),
        "gone for seconds: a session host restart"
    );
    alert(&fx, T0 + 120.0).await;
    alert(&fx, T0 + 130.0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&["[alert] Ann pane gone"])
    );
    let told = &fx.told.sent()[0];
    assert_eq!(told.0, "Lead");
    assert!(body(told).contains("- session: Ann"));
    assert!(body(told).contains("- since: "));
    fx.host.child("Ann");
    alert(&fx, T0 + 180.0).await;
    alert(&fx, T0 + 240.0).await;
    assert_eq!(fx.told.sent().len(), 1);
    fx.host.gone("Ann");
    alert(&fx, T0 + 300.0).await;
    alert(&fx, T0 + 360.0).await;
    assert_eq!(fx.told.heads("[alert]").len(), 2);
}

#[tokio::test]
async fn a_notice_that_fails_is_told_again_next_pass_and_only_once_it_lands() {
    let fx = alert_fx();
    fx.host.gone("Ann");
    alert(&fx, T0).await;
    fx.told.fail_next("HTTP 502");
    alert(&fx, T0 + 60.0).await;
    none(&fx.told.sent());
    alert(&fx, T0 + 120.0).await;
    alert(&fx, T0 + 180.0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&["[alert] Ann pane gone"])
    );
    assert_eq!(*fx.told.tries.lock().unwrap(), 2);
}

#[tokio::test]
async fn ticket_alerts_the_main_acts_on_are_told_once_and_never_their_clearing() {
    let fx = alert_fx();
    fx.ticket("a", "Ann", T0, None);
    let since = overlord_core::state::parse_ts("2026-11-22T03:40:00Z").unwrap();
    let open = |kind: SubjectAlertKind, detail: &str| {
        record_alert(
            &fx.db(),
            KEY,
            "a",
            kind,
            Some(&Fact {
                since,
                detail: detail.to_owned(),
            }),
            T0,
            "",
        )
        .unwrap();
    };
    open(SubjectAlertKind::Stall, "Ann idle since then");
    open(
        SubjectAlertKind::AssignedNoTurn,
        "assigned then; pane Ann idle; no turn on record",
    );
    open(
        SubjectAlertKind::WaitReleased,
        "Ann idle since its wait was released at then",
    );
    alert(&fx, T0 + 60.0).await;
    alert(&fx, T0 + 120.0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&[
            "[alert] Ann stalled on a",
            "[alert] a Ann idle since its wait was released at then",
        ])
    );
    let sent = fx.told.sent();
    let text = body(&sent[0]);
    assert!(text.contains("- session: Ann"));
    assert!(text.contains("- task: a"));
    assert!(text.contains("- since: 2026-11-22T03:40:00Z"));
    record_alert(
        &fx.db(),
        KEY,
        "a",
        SubjectAlertKind::Stall,
        None,
        T0 + 150.0,
        "turn",
    )
    .unwrap();
    alert(&fx, T0 + 180.0).await;
    alert(&fx, T0 + 240.0).await;
    assert_eq!(fx.told.sent().len(), 2);
}

#[tokio::test]
async fn a_host_alert_shows_in_every_workspace_but_tells_nobody() {
    let fx = alert_fx();
    crate::store::host_alerts::put(
        &fx.db(),
        "memory-pressure",
        "builds paused",
        "memory at 82%",
        Some(120),
        T0,
    )
    .unwrap();
    let now = current_alerts(&fx.swarm, KEY, T0 + 1.0, false)
        .await
        .unwrap();
    let host: Vec<_> = now.iter().filter(|a| a.kind == AlertKind::Host).collect();
    assert_eq!(host.len(), 1);
    assert_eq!(host[0].what, "builds paused");

    alert(&fx, T0 + 1.0).await;
    none(&fx.told.sent());

    let lapsed = current_alerts(&fx.swarm, KEY, T0 + 121.0, false)
        .await
        .unwrap();
    assert!(
        lapsed.iter().all(|a| a.kind != AlertKind::Host),
        "an alert nobody renews lapses"
    );
}

#[tokio::test]
async fn a_third_failed_backup_in_a_row_is_told_once_per_episode() {
    let fx = alert_fx();
    let backup = |at: f64, ok: bool| {
        fx.db()
            .conn()
            .execute(
                "INSERT INTO backups (started_ts, ended_ts, ok, error) VALUES (?, ?, ?, ?)",
                rusqlite::params![
                    at,
                    at + 5.0,
                    i64::from(ok),
                    (!ok).then_some("BackupError: rsync exited 255: Host key verification failed.")
                ],
            )
            .unwrap();
    };
    for at in [T0, T0 + 600.0, T0 + 1200.0] {
        backup(at, false);
    }
    alert(&fx, T0 + 1260.0).await;
    assert!(
        fx.told.heads("[alert]").is_empty(),
        "only the workspace taking backups"
    );
    fx.sql(&format!(
        "INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts)
         VALUES ('{KEY}', 'backup', '7 * * * *', 'backup.run', {T0}, {T0})"
    ));
    alert(&fx, T0 + 1300.0).await;
    alert(&fx, T0 + 1360.0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&["[alert] off-host backup failing"])
    );
    let sent = fx.told.sent();
    let text = body(&sent[0]);
    assert!(text.contains("3 runs in a row"));
    assert!(text.contains("Host key verification failed"));
    backup(T0 + 1800.0, true);
    alert(&fx, T0 + 1900.0).await;
    for at in [T0 + 2400.0, T0 + 3000.0, T0 + 3600.0] {
        backup(at, false);
    }
    alert(&fx, T0 + 3700.0).await;
    assert_eq!(fx.told.heads("[alert]").len(), 2);
}

/// The incident of 2026-12-11: a `backup.target` restored on a host whose `backup.workspace` was never carried, so no
/// run fails — nothing is scheduled. The alert pass must tell it, and re-tell a new cause under a new episode.
#[tokio::test]
async fn a_target_with_no_hourly_schedule_is_told_once_per_cause() {
    let fx = alert_fx();
    let daemon = DaemonFile::of(&fx.world.env);
    daemon
        .write("OVERLORD_BACKUP_TARGET", "nas:/backups")
        .unwrap();

    alert(&fx, T0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&["[alert] off-host backup not scheduled"])
    );
    let sent = fx.told.sent();
    assert!(
        body(&sent[0]).contains("overlord config set --id backup.workspace"),
        "{}",
        body(&sent[0])
    );

    // One episode: the same cause is never told twice.
    alert(&fx, T0 + 60.0).await;
    alert(&fx, T0 + 120.0).await;
    assert_eq!(fx.told.sent().len(), 1);

    // The fix the alert names: a workspace, then a restart's row — now off, a new cause and a new episode.
    daemon.write("backup.workspace", KEY).unwrap();
    alert(&fx, T0 + 180.0).await;
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&[
            "[alert] off-host backup not scheduled",
            "[alert] off-host backup not scheduled",
        ])
    );
    fx.sql(&format!(
        "INSERT INTO crons (workspace, name, schedule, action, enabled, created_ts, updated_ts)
         VALUES ('{KEY}', 'backup', '7 * * * *', 'backup.run', 0, {T0}, {T0})"
    ));
    alert(&fx, T0 + 240.0).await;
    let last = fx.told.sent().pop().expect("the switched-off row is told");
    assert!(
        body(&last).contains(&format!(
            "overlord cron enable --project {KEY} --name backup"
        )),
        "{}",
        body(&last)
    );

    // Switching it on ends the episode, and a run that then fails is the other alert's business.
    fx.sql(&format!(
        "UPDATE crons SET enabled=1 WHERE workspace='{KEY}' AND name='backup'"
    ));
    alert(&fx, T0 + 300.0).await;
    assert_eq!(fx.told.sent().len(), 3, "an enabled row is no alert");
}

/// A host that backs nothing up is its own choice: no target, no alert, whatever the schedule says.
#[tokio::test]
async fn no_target_configured_is_never_an_alert() {
    let fx = alert_fx();
    DaemonFile::of(&fx.world.env)
        .write("backup.workspace", KEY)
        .unwrap();
    alert(&fx, T0).await;
    alert(&fx, T0 + 60.0).await;
    none(&fx.told.sent());
}

// ---------------------------------------------------------------------------------------------------------------
// prs

fn pr_fx() -> Fx {
    let fx = Fx::new();
    fx.session("Ann");
    fx.exec
        .on("rev-parse --abbrev-ref HEAD", Ran::ok("feat/s\n"));
    fx.exec
        .on("remote get-url origin", Ran::ok("git@github.com:o/r.git\n"));
    fx.exec
        .on("gh pr list", Ran::ok(format!("[{}]", pr_json("OPEN"))));
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    fx
}

/// The pull request the `prs` pass read for `slug`: its newest link's number and URL.
fn recorded(fx: &Fx, slug: &str) -> (Option<i64>, Option<String>) {
    match crate::store::task_links::primary_pr(&fx.db(), KEY, slug).unwrap() {
        Some((repo, pr)) => (
            Some(pr),
            Some(format!("https://github.com/{repo}/pull/{pr}")),
        ),
        None => (None, None),
    }
}

async fn prs(fx: &Fx, memory: &mut PrMemory, t: f64) {
    fx.at(t);
    refresh_due_prs(&fx.swarm, &fx.exec(), memory)
        .await
        .unwrap();
}

/// The batched GitHub reads the passes made (`merge::gh_batch`).
fn graphql_calls(fx: &Fx) -> Vec<String> {
    fx.exec.calls("gh api graphql")
}

#[tokio::test]
async fn a_tickets_pull_request_is_read_by_its_branch_at_most_once_per_ttl() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    prs(&fx, &mut memory, T0).await;
    assert_eq!(recorded(&fx, "s"), (Some(7), Some(PR.to_owned())));
    let calls = graphql_calls(&fx);
    assert_eq!(
        calls.len(),
        1,
        "its branch and its set in one call: {calls:?}"
    );
    assert!(
        calls[0].contains("-f owner=o -f name=r -f n0=feat/s")
            && calls[0].contains(" open: pullRequests("),
        "{}",
        calls[0]
    );
    prs(&fx, &mut memory, T0 + 10.0).await;
    assert_eq!(graphql_calls(&fx).len(), 1);
    prs(&fx, &mut memory, T0 + PR_TTL_SECONDS + 1.0).await;
    assert_eq!(graphql_calls(&fx).len(), 2);
}

#[tokio::test]
async fn the_tickets_of_one_repository_are_read_in_one_github_call() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.ticket("u", "Ann", T0, Some("/wt/u"));
    fx.exec.on("-C /wt/u rev-parse", Ran::ok("feat/u\n"));
    prs(&fx, &mut memory, T0).await;
    let calls = graphql_calls(&fx);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].contains("-f n0=feat/s -f n1=feat/u"),
        "{}",
        calls[0]
    );
    assert_eq!(recorded(&fx, "s").0, Some(7));
    assert_eq!(
        recorded(&fx, "u"),
        (None, None),
        "the read answers #7 for both branches: one pull request is one task's, the first to claim it"
    );
}

/// A repository name GitHub now gives another repository: the round moves the earlier one's links off the name before it
/// reads a set, its live slot with them (cancelled: its repository is gone), so the old task neither settles nor claims
/// the new repository's #7, a task read by the number of a link that moved records nothing under the name, and the
/// task whose branch it is records #7 with the new repository's id.
#[tokio::test]
async fn a_reused_repo_names_new_pull_request_goes_to_its_branchs_task_not_the_old_repositorys() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.exec.on("repo-id o/r", Ran::ok("1234"));
    fx.exec.on(
        "gh api repositories/777",
        Ran {
            out: r#"{"message":"Not Found","status":"404"}"#.to_owned(),
            ..Ran::code(1)
        },
    );
    fx.exec.on("--head feat/old", Ran::ok("[]"));
    fx.ticket("old", "Ann", T0, None);
    fx.ticket("gone", "Ann", T0, Some("/wt/gone"));
    fx.exec.on("-C /wt/gone", Ran::code(128));
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
           VALUES ('{KEY}', 5, 'o/r', 'main', 'old', 'Ann', 7, 'h', 'ready', 0, 0);
         INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, slot_no, seen_ts, repo_id)
           VALUES ('{KEY}', 'old', 'o/r', 7, 'open', 'feat/old', 'merge-slot', 5, 0, 777),
                  ('{KEY}', 'gone', 'o/r', 3, 'merged', 'feat/gone', 'branch', NULL, 0, 777);"
    ));
    prs(&fx, &mut memory, T0).await;
    let links: Vec<String> = fx
        .db()
        .conn()
        .prepare(
            "SELECT slug || ' ' || repo || '#' || pr || ' ' || state || ' id=' || COALESCE(repo_id, '-')
               FROM task_links ORDER BY slug",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        links,
        // `pr_fx`'s `gh pr view` answers #7 merged: the set read settles it so.
        [
            "gone o/r-deleted-777#3 merged id=777",
            "old o/r-deleted-777#7 open id=777",
            "s o/r#7 merged id=1234"
        ]
    );
    let slot: String = fx
        .db()
        .conn()
        .query_row(
            "SELECT repo || ' ' || state FROM merge_slot WHERE slot_no = 5",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(slot, "o/r-deleted-777 cancelled");
    assert_eq!(recorded(&fx, "s").0, Some(7));
}

/// `repo || ' ' || state` of merge slot `slot_no`.
fn slot_place(fx: &Fx, slot_no: i64) -> String {
    fx.db()
        .conn()
        .query_row(
            "SELECT repo || ' ' || state FROM merge_slot WHERE slot_no = ?1",
            [slot_no],
            |r| r.get(0),
        )
        .unwrap()
}

async fn adopt_o_r(fx: &Fx) -> Result<(), Error> {
    let exec = fx.exec();
    let c = crate::merge::attach::AttachCtx {
        db: &fx.swarm.db,
        exec: &exec,
        github: &fx.swarm.github,
        notify: fx.told.as_ref(),
        key: KEY,
        now: T0,
    };
    crate::merge::attach::adopt_repo_name(&c, "o/r", 1234).await
}

/// Old ticket's slot 5 rides o/r#7 of repository 777, which GitHub now names `o/r-old`, where slot 6 already holds
/// that pull request live.
fn stranded_slot(fx: &Fx) {
    fx.exec.on(
        "gh api repositories/777",
        Ran::ok(r#"{"full_name":"o/r-old"}"#),
    );
    fx.ticket("old", "Ann", T0, None);
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
           VALUES ('{KEY}', 5, 'o/r', 'main', 'old', 'Ann', 7, 'h', 'ready', 0, 0),
                  ('{KEY}', 6, 'o/r-old', 'main', 'old', 'Ann', 7, 'h', 'ready', 0, 0);
         INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, slot_no, seen_ts, repo_id)
           VALUES ('{KEY}', 'old', 'o/r', 7, 'open', 'feat/old', 'merge-slot', 5, 0, 777);"
    ));
}

/// A live slot the adopt cannot move, because the destination already holds its pull request's live slot, is cancelled
/// and moved there all the same: under the name it would put o/r#7 back in its task's set. The orchestrator hears it.
#[tokio::test]
async fn a_slot_whose_pull_request_is_live_at_the_destination_is_cancelled_there_and_leaves_the_set()
 {
    let fx = pr_fx();
    orchestrator(&fx);
    stranded_slot(&fx);
    adopt_o_r(&fx).await.unwrap();
    assert_eq!(slot_place(&fx, 5), "o/r-old cancelled");
    assert_eq!(slot_place(&fx, 6), "o/r-old ready");
    assert_eq!(
        crate::merge::slots::prs_of_ticket(&fx.db(), KEY, "old").unwrap(),
        [("o/r-old".to_owned(), 7), ("o/r-old".to_owned(), 7)]
    );
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Orch");
    assert_eq!(head(&sent[0]), "[merge] #5 o/r-old#7");
    assert_eq!(
        body(&sent[0]),
        "overlord cancelled slot #5: its pull request is of a repository that no longer bears the name o/r. Nothing \
         to call."
    );
}

/// An ordered slot whose pending link was recorded for the repository that bore the name, now deleted, can no longer
/// land either: cancelled, its pending link gone.
#[tokio::test]
async fn an_ordered_slot_of_a_deleted_repository_is_cancelled() {
    let fx = pr_fx();
    fx.exec.on(
        "gh api repositories/777",
        Ran {
            out: r#"{"message":"Not Found","status":"404"}"#.to_owned(),
            ..Ran::code(1)
        },
    );
    fx.ticket("old", "Ann", T0, None);
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, head_sha, state, ordered_ts, updated_ts)
           VALUES ('{KEY}', 8, 'o/r', 'main', 'old', 'Ann', '', 'ordered', 0, 0);
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts, repo_id)
           VALUES ('{KEY}', 'old', 'o/r', 'main', 'feat/old', NULL, 'pending', 'merge-slot', 8, 0, 777);"
    ));
    adopt_o_r(&fx).await.unwrap();
    assert_eq!(slot_place(&fx, 8), "o/r-deleted-777 cancelled");
    assert_eq!(
        crate::store::task_links::pending_of_slot(&fx.db(), KEY, 8).unwrap(),
        None
    );
}

/// The links' move and the cancels land together: a cancel that fails leaves the links, the slots and the orchestrator
/// as they were.
#[tokio::test]
async fn a_cancel_that_fails_rolls_the_adopt_back() {
    let fx = pr_fx();
    orchestrator(&fx);
    stranded_slot(&fx);
    fx.sql(
        "CREATE TRIGGER refuse_cancel BEFORE INSERT ON merge_event WHEN NEW.kind = 'cancelled'
           BEGIN SELECT RAISE(ABORT, 'cancel refused'); END;",
    );
    let err = adopt_o_r(&fx).await.unwrap_err();
    assert!(
        err.message().contains("cancel refused"),
        "{}",
        err.message()
    );
    assert_eq!(slot_place(&fx, 5), "o/r ready");
    let link: String = fx
        .db()
        .conn()
        .query_row(
            "SELECT repo || ' ' || repo_id FROM task_links WHERE slug = 'old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(link, "o/r 777");
    none(&fx.told.sent());
}

/// A round whose adopt fails keeps the earlier repository's o/r#7 link under the name: the checks of the new
/// repository's #7 are never written onto it.
#[tokio::test]
async fn a_failed_adopt_never_writes_the_new_pull_requests_checks_onto_the_old_link() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.exec.on("repo-id o/r", Ran::ok("1234"));
    fx.exec
        .on("gh api repositories/777", Ran::code(1).with_err("HTTP 502"));
    fx.exec.on(
        "gh pr list",
        Ran::ok(
            json!([{
                "number": 7, "url": PR, "state": "OPEN", "headRefOid": "4b3097f0", "headRefName": "feat/s",
                "baseRefName": "main",
                "statusCheckRollup": [{
                    "name": "pr / rust", "status": "COMPLETED", "conclusion": "FAILURE",
                    "detailsUrl": "https://ci.example/repos/1/pipeline/9",
                }],
            }])
            .to_string(),
        ),
    );
    fx.ticket("old", "Ann", T0, None);
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts, repo_id)
           VALUES ('{KEY}', 'old', 'o/r', 7, 'open', 'feat/old', 'branch', 0, 777);"
    ));
    prs(&fx, &mut memory, T0).await;
    assert_eq!(
        fx.exec.calls("gh api repositories/777").len(),
        1,
        "the adopt ran and failed"
    );
    let checks: i64 = fx
        .db()
        .conn()
        .query_row("SELECT count(*) FROM task_link_checks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(checks, 0);
}

#[tokio::test]
async fn a_worktree_removed_after_its_merge_is_read_by_the_pull_request_it_recorded() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.exec.on("rev-parse --abbrev-ref HEAD", Ran::code(128));
    fx.ticket("s", "Ann", T0, Some("/wt/gone"));
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
         VALUES ('{KEY}', 's', 'o/r', 7, 'merged', 'branch', 0)"
    ));
    prs(&fx, &mut memory, T0).await;
    let calls = graphql_calls(&fx);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].contains("p7: pullRequest(number: 7)"),
        "{}",
        calls[0]
    );
    assert!(
        !calls[0].contains(" n0="),
        "no branch to read it by: {}",
        calls[0]
    );
    assert_eq!(
        memory[&(KEY.to_owned(), "s".to_owned())].1,
        Some(overlord_core::github::PrState::Merged)
    );
}

#[tokio::test]
async fn a_ticket_with_no_worktree_is_read_on_its_slots_repository_and_one_with_neither_never() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.ticket("s", "Ann", T0, None);
    fx.ticket("t", "Ann", T0, None);
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES ('{KEY}', 1, 'o/r', 'main', 7, 's', 'Ann', 'abc', 'ready', {T0}, {T0})"
    ));
    prs(&fx, &mut memory, T0).await;
    let calls = graphql_calls(&fx);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].contains("-f owner=o -f name=r -f n0=feat/s"),
        "{}",
        calls[0]
    );
    assert_eq!(recorded(&fx, "s").0, Some(7));
    assert_eq!(recorded(&fx, "t"), (None, None));
}

#[tokio::test]
async fn a_repository_whose_read_fails_waits_its_ttl_and_never_holds_back_another_repositorys_tickets()
 {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    for slug in ["f1", "f2", "f3"] {
        fx.ticket(slug, "Ann", T0, Some(&format!("/wt/{slug}")));
    }
    fx.ticket("z", "Ann", T0, Some("/wt/z"));
    fx.exec.on("-C /wt/z rev-parse", Ran::ok("feat/z\n"));
    fx.exec.on(
        "-C /wt/z remote get-url origin",
        Ran::ok("git@github.com:o/z.git\n"),
    );
    fx.exec
        .on("-f owner=o -f name=r -f", Ran::code(1).with_err("HTTP 502"));
    prs(&fx, &mut memory, T0).await;
    assert_eq!(
        fx.exec.calls("-f name=r -f").len(),
        1,
        "one call for o/r's three tickets"
    );
    assert_eq!(recorded(&fx, "f1"), (None, None));
    assert_eq!(
        recorded(&fx, "z"),
        (Some(7), Some("https://github.com/o/z/pull/7".to_owned()))
    );
    prs(&fx, &mut memory, T0 + 60.0).await;
    assert_eq!(
        fx.exec.calls("-f name=r -f").len(),
        1,
        "a failed read waits its TTL like any other"
    );
}

/// `gh pr list --state open`'s reply for the given `(number, head, base, body)` pull requests.
fn open_list(prs: &[(i64, &str, &str, &str)]) -> String {
    Value::Array(
        prs.iter()
            .map(|(number, head, base, body)| {
                json!({ "number": number, "headRefName": head, "baseRefName": base, "body": body })
            })
            .collect(),
    )
    .to_string()
}

/// `s`, Ann's, in `/wt/s` on `feat/s`, whose own PR #7 merged at `T0 + 10` through its merge slot; its worktree went
/// from `feat/s` to `feat/s-wrapper`.
fn merged_ticket_with_siblings(fx: &Fx) {
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES ('{KEY}', 1, 'o/r', 'main', 7, 's', 'Ann', 'abc', 'merged', {T0}, {T0});
         INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES ('{KEY}', 1, {}, 'merged', 'abc');",
        T0 + 10.0
    ));
    fx.exec
        .on("gh pr list", Ran::ok(format!("[{}]", pr_json("MERGED"))));
    fx.exec.on(
        "reflog show",
        Ran::ok("checkout: moving from feat/s to feat/s-wrapper\ncheckout: moving from main to feat/s\n"),
    );
}

fn held_by(fx: &Fx, slug: &str) -> Vec<(i64, String, String)> {
    let db = fx.db();
    let mut stmt = db
        .conn()
        .prepare("SELECT pr, state, how FROM task_links WHERE workspace=? AND slug=? ORDER BY pr")
        .unwrap();
    stmt.query_map([KEY, slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[tokio::test]
async fn the_set_holds_every_pull_request_of_the_tickets_branches_its_marker_or_its_stack_and_settles_them_merged()
 {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    merged_ticket_with_siblings(&fx);
    fx.exec.on(
        "--state open",
        Ran::ok(open_list(&[
            (8, "feat/s-wrapper", "main", "Depends on o/r#7"),
            (9, "feat/s-contracts", "feat/s-wrapper", "stacked"),
            (10, "feat/else", "main", "Ticket: s"),
            (11, "feat/unrelated", "main", "Ticket: another"),
        ])),
    );
    prs(&fx, &mut memory, T0 + 20.0).await;
    assert_eq!(
        held_by(&fx, "s"),
        [
            (7, "merged".to_owned(), "branch".to_owned()),
            (8, "open".to_owned(), "branch".to_owned()),
            (9, "open".to_owned(), "stack".to_owned()),
            (10, "open".to_owned(), "marker".to_owned()),
        ]
    );

    // All three merge: the next read settles them.
    fx.exec.on("--state open", Ran::ok("[]"));
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    let later = T0 + 20.0 + PR_TTL_SECONDS + 1.0;
    prs(&fx, &mut memory, later).await;
    assert_eq!(
        held_by(&fx, "s")
            .iter()
            .map(|r| r.1.as_str())
            .collect::<Vec<_>>(),
        ["merged"; 4]
    );
}

#[tokio::test]
async fn a_failed_read_of_the_open_pull_requests_still_records_the_branch_pull_request() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    merged_ticket_with_siblings(&fx);
    // The listing fails (a bad reply here); the pull request of the branch itself still reads.
    fx.exec.on("--state open", Ran::code(1));
    prs(&fx, &mut memory, T0 + 20.0).await;
    assert_eq!(recorded(&fx, "s").0, Some(7));
}

// ---------------------------------------------------------------------------------------------------------------
// todos

/// The `ticket.closed` events queued for Vigie, as `(workspace, slug, closed_ts)`.
fn queued_closes(fx: &Fx) -> Vec<(String, String, f64)> {
    let db = fx.db();
    let mut stmt = db
        .conn()
        .prepare("SELECT payload FROM vigie_outbox WHERE type='ticket.closed' ORDER BY created_ts")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|payload| {
            let data: Value = serde_json::from_str(&payload.unwrap()).unwrap();
            (
                data["workspace"].as_str().unwrap().to_owned(),
                data["slug"].as_str().unwrap().to_owned(),
                data["closed_ts"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_todos_pass_tells_vigie_a_linked_ticket_closed_behind_the_hooks_back_once_vigie_is_on()
{
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    let fake = FakeVigie::start(&fx.world.env);
    fake.route(
        "GET",
        "/v1/links",
        Answer::json(200, &json!([{"workspace": KEY, "slug": "a"}])),
    );
    let mut pass = LinksPass::default();
    // Closed behind the hooks' back: only the daemon's pass sees it, and only while Vigie is on.
    fx.sql(&format!(
        "UPDATE subjects SET closed_ts={} WHERE workspace='{KEY}' AND slug='a'",
        T0 + 10.0
    ));
    fx.at(T0 + 20.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(queued_closes(&fx).len(), 0);
    assert!(fake.requests().is_empty(), "Vigie is off: nothing is asked");

    let file = DaemonFile::of(&fx.world.env);
    file.write(vigie_config::URL_SETTING, &fake.url()).unwrap();
    file.write(vigie_config::ENABLED_SETTING, "on").unwrap();
    vigie_config::write_token(&fx.world.env, "vigie-token").unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        queued_closes(&fx),
        [(KEY.to_owned(), "a".to_owned(), T0 + 10.0)]
    );
    assert_eq!(fake.requests_to("GET", "/v1/links").len(), 1);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        queued_closes(&fx).len(),
        1,
        "one event per ticket, not one per round"
    );
}

// ── slots: a merge slot settles on GitHub and the clock once its sessions are told ─────────────────────────────────

const MERGE_REPO: &str = "alice-dev/minutier";
const HEAD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Ann's merge slot #1 holding `MERGE_REPO#5` on `HEAD_A`, in `state`; a called one's call ran out at `T0 + 60`.
fn merge_slot(fx: &Fx, state: &str) {
    fx.session("Ann");
    let expires = if state == "called" {
        (T0 + 60.0).to_string()
    } else {
        "NULL".to_owned()
    };
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts)
         VALUES ('{KEY}', 'fix', '', 'Ann', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, called_ts,
                                 expires_ts, phase_ts, updated_ts)
         VALUES ('{KEY}', 1, '{MERGE_REPO}', 5, 'main', 'fix', 'Ann', '{HEAD_A}', '{state}', {T0}, {T0}, {expires}, {T0}, {T0});
         INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
         VALUES ('{KEY}', 'fix', lower('{MERGE_REPO}'), 'main', 'fix', 5, 'open', 'merge-slot', 1, {T0})"
    ));
}

/// `gh pr view` of `#5` merged on [`HEAD_A`] as `merge`.
fn merged_on_head_a(merge: &str) -> Ran {
    Ran::ok(
        json!({
            "state": "MERGED", "title": "fix: x", "headRefOid": HEAD_A, "headRefName": "fix", "baseRefName": "main",
            "mergeCommit": { "oid": merge },
        })
        .to_string(),
    )
}

/// The task-link notices the slot's holder `Ann` was sent, as `(header line, body)`.
fn holder_notices(fx: &Fx) -> Vec<(String, String)> {
    fx.told
        .sent()
        .iter()
        .filter(|n| n.0 == "Ann" && head(n).contains("task link"))
        .map(|n| (head(n).to_owned(), body(n).to_owned()))
        .collect()
}

fn link_state(fx: &Fx, pr: i64) -> String {
    fx.db()
        .conn()
        .query_row(
            "SELECT state FROM task_links WHERE workspace=?1 AND pr=?2",
            rusqlite::params![KEY, pr],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn a_merged_slot_tells_its_holder_what_of_its_task_is_still_to_land() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
         VALUES ('{KEY}', 'fix', 'o/s', 'main', 'feat/b', NULL, 'pending', 'merge-slot', 2, {T0})"
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on("gh pr view", merged_on_head_a(HEAD_B));
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(link_state(&fx, 5), "merged");
    let told = holder_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "[fix] task link: alice-dev/minutier#5 merged");
    for part in [
        "`alice-dev/minutier#5` (slot #1) merged as bbbbbbb. Still to land: o/s (branch `feat/b`, no pull request yet).",
        r#""event":"pr-merged","slot":1,"repo":"alice-dev/minutier","pr":5"#,
        r#""left":[{"repo":"o/s","branch":"feat/b","pr":null}]"#,
    ] {
        assert!(told[0].1.contains(part), "{part:?} not in\n{}", told[0].1);
    }
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(holder_notices(&fx).len(), 1, "a merge is told once");
}

#[tokio::test]
async fn the_last_pull_request_of_a_task_to_merge_tells_its_holder_every_one_merged() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
         VALUES ('{KEY}', 'fix', 'o/s', 'main', 'feat/b', 3, 'merged', 'branch', NULL, {T0})"
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on("gh pr view", merged_on_head_a(HEAD_B));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let told = holder_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "[fix] task link: every pull request merged");
    for part in [
        "every pull request of this task has merged (alice-dev/minutier#5, o/s#3)",
        "else close the task (`subject_close` with a note)",
        r#""event":"all-merged","slot":1"#,
    ] {
        assert!(told[0].1.contains(part), "{part:?} not in\n{}", told[0].1);
    }
}

#[tokio::test]
async fn a_slot_whose_pull_request_was_closed_unmerged_tells_its_holder() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({"state": "CLOSED", "title": "fix: x", "headRefOid": HEAD_A, "headRefName": "fix", "baseRefName": "main"})
                .to_string(),
        ),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Cancelled);
    assert_eq!(link_state(&fx, 5), "closed");
    let told = holder_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "[fix] task link: alice-dev/minutier#5 closed");
    assert!(
        told[0].1.starts_with(
            "`alice-dev/minutier#5` (slot #1) was closed unmerged: the slot is cancelled."
        ),
        "{}",
        told[0].1
    );
}

#[tokio::test]
async fn a_merge_notice_its_holder_refused_is_sent_again_next_round_and_then_never() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on("gh pr view", merged_on_head_a(HEAD_B));
    let mut pass = SlotsPass::new(fx.exec());
    fx.told.refuse(Some("rpc Ann is not running"));
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Merged);
    let told = |kind: &str| count_events(&fx.db(), KEY, 1, kind).unwrap();
    assert_eq!(told(crate::merge::link_notice::SETTLED_TOLD), 0);
    fx.told.refuse(None);
    pass.run(&fx.swarm).await.unwrap();
    let notices = holder_notices(&fx);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].0, "[fix] task link: every pull request merged");
    assert!(
        notices[0].1.contains("merged as bbbbbbb"),
        "{}",
        notices[0].1
    );
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(holder_notices(&fx).len(), 1, "told once it landed");
    assert_eq!(told(crate::merge::link_notice::SETTLED_TOLD), 1);
}

/// Ann's slot #1 merged `MERGE_REPO#5` into main as [`HEAD_B`] at `merged_at` (its merge already told), its task `fix`
/// open, and main's history shows `main / rust` red on that merge commit.
fn merged_with_red_push_at(fx: &Fx, merged_at: f64) {
    merge_slot(fx, "merged");
    fx.sql(&format!(
        "UPDATE task_links SET state='merged', merge_sha='{HEAD_B}', seen_ts={T0} WHERE workspace='{KEY}' AND slot_no=1;
         INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES ('{KEY}', 1, {merged_at}, 'merged', '{HEAD_A}');
         INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES ('{KEY}', 1, {merged_at}, '{}', 'merged');",
        crate::merge::link_notice::SETTLED_TOLD
    ));
    // A repository `ci_main` does not watch: a push red here is the orchestrator's to hear, not its.
    crate::store::stored::store_value(&fx.db(), KEY, "ci-main.repo", "other/repo", T0).unwrap();
    let history = json!({ "data": { "repository": { "ref": { "target": { "history": { "nodes": [{
        "oid": HEAD_B, "messageHeadline": "fix: x (#5)", "committedDate": "2026-12-12T10:00:00Z",
        "author": { "name": "Ann" },
        "statusCheckRollup": { "contexts": { "nodes": [
            { "name": "main / rust", "status": "COMPLETED", "conclusion": "FAILURE",
              "detailsUrl": "https://ci.example/repos/1/pipeline/9/1" },
            { "name": "main / web", "status": "COMPLETED", "conclusion": "SUCCESS",
              "detailsUrl": "https://ci.example/repos/1/pipeline/9/2" }
        ] } }
    }] } } } } } });
    fx.exec.on("history(first:", Ran::ok(history.to_string()));
}

fn merged_with_red_push(fx: &Fx) {
    merged_with_red_push_at(fx, T0);
}

#[tokio::test]
async fn a_push_pipeline_red_on_a_merge_commit_is_told_to_its_holder_once() {
    let fx = Fx::new();
    orchestrator(&fx);
    merged_with_red_push(&fx);
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    let told = holder_notices(&fx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0].0,
        "[fix] task link: alice-dev/minutier#5 merged, push CI red: main / rust"
    );
    for part in [
        "main / rust failed in the push pipeline of bbbbbbb on main, after your pull request `alice-dev/minutier#5` (slot #1)",
        r#""on":"push""#,
    ] {
        assert!(told[0].1.contains(part), "{part:?} not in\n{}", told[0].1);
    }
    assert!(
        ci_red_heads(&fx).is_empty(),
        "the holder heard it: the orchestrator is not told"
    );
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        holder_notices(&fx).len(),
        1,
        "said once for this commit and check"
    );
}

#[tokio::test]
async fn a_link_merged_more_than_a_day_ago_is_not_watched_though_it_was_read_since() {
    let fx = Fx::new();
    orchestrator(&fx);
    merged_with_red_push_at(&fx, T0 - crate::merge::post_merge::WINDOW_SECONDS - 1.0);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    none(&holder_notices(&fx));
    none(&fx.exec.calls("history(first:"));
}

#[tokio::test]
async fn a_push_pipeline_red_after_a_closed_tasks_merge_is_told_to_the_orchestrator() {
    let fx = Fx::new();
    orchestrator(&fx);
    merged_with_red_push(&fx);
    fx.sql(&format!(
        "UPDATE subjects SET closed_ts={T0} WHERE workspace='{KEY}' AND slug='fix'"
    ));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    none(&holder_notices(&fx));
    let orch: Vec<(String, String)> = fx
        .told
        .sent()
        .into_iter()
        .filter(|n| n.0 == "Orch")
        .collect();
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert_eq!(
        head(&orch[0]),
        format!(
            "[merge] CI red alice-dev/minutier#main push {HEAD_B}: main / rust https://ci.example/repos/1/pipeline/9/1"
        )
    );
    assert!(body(&orch[0]).contains("its task is closed: tell the main session (`BLOCKED:`)"));
}

fn merge_slot_now(fx: &Fx) -> Slot {
    slot_of_no(&fx.db(), KEY, 1).unwrap().unwrap()
}

/// The workspace's orchestrator, `Orch`.
fn orchestrator(fx: &Fx) {
    fx.sql(&format!(
        "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('orchestrator', '{KEY}', 'Orch', {T0})"
    ));
}

#[tokio::test]
async fn an_expired_call_settles_though_its_notice_is_refused_and_is_told_once() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    fx.at(T0 + 120.0);
    let mut pass = SlotsPass::new(fx.exec());
    fx.told.fail_next("rpc Ann is not running");
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Expired);
    // Ann's notice was refused, and no orchestrator runs: the main session hears it.
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Lead");
    assert_eq!(
        head(&sent[0]),
        format!("[overlord-merge] #1 {MERGE_REPO}#5 needs you")
    );
    assert!(
        body(&sent[0]).starts_with("No orchestrator could not be told (none runs): "),
        "{sent:?}"
    );
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(fx.told.sent().len(), 1, "a settle is told once");
}

#[tokio::test]
async fn an_expired_call_of_a_retired_worker_is_told_to_the_orchestrator_alone() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    orchestrator(&fx);
    fx.sql(&format!(
        "UPDATE sessions SET retired_ts={T0} WHERE workspace='{KEY}' AND name='Ann'"
    ));
    fx.at(T0 + 120.0);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Expired);
    assert_eq!(
        fx.told.sent(),
        [(
            "Orch".to_owned(),
            format!(
                "[merge] #1 {MERGE_REPO}#5\nfrom overlord\n\nslot #1's land ran out of time unmerged (no step \
                 recorded): call it again once its session marks it ready, or call the base's next."
            )
        )]
    );
}

#[tokio::test]
async fn one_round_reads_every_slot_of_a_repository_in_one_github_call() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES ('{KEY}', 2, '{MERGE_REPO}', 6, 'main', 'fix', 'Ann', '{HEAD_B}', 'preparing', {T0}, {T0})"
    ));
    let open = |head: &str| {
        json!({ "state": "OPEN", "title": "fix: x", "headRefOid": head, "headRefName": "fix", "baseRefName": "main" })
            .to_string()
    };
    fx.exec.on(
        &format!("gh pr view 5 --repo {MERGE_REPO}"),
        Ran::ok(open(HEAD_A)),
    );
    fx.exec.on(
        &format!("gh pr view 6 --repo {MERGE_REPO}"),
        Ran::ok(open(HEAD_B)),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let reads = fx.exec.calls("gh api graphql");
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert!(
        reads[0].contains("p5: pullRequest(number: 5)")
            && reads[0].contains("p6: pullRequest(number: 6)"),
        "{}",
        reads[0]
    );
    assert!(
        fx.exec.calls("gh pr view").is_empty(),
        "no slot is read on its own"
    );
}

#[tokio::test]
async fn a_merged_slot_whose_orchestrator_refuses_is_told_to_the_main_session() {
    let fx = Fx::new();
    merge_slot(&fx, "called");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "MERGED",
                "title": "fix: x",
                "headRefOid": HEAD_A,
                "headRefName": "fix",
                "baseRefName": "main",
            })
            .to_string(),
        ),
    );
    fx.told.fail_next("rpc Orch is not running");
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Merged);
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 2, "the main session, then its holder: {sent:?}");
    assert_eq!(sent[0].0, "Lead");
    assert_eq!(
        head(&sent[0]),
        format!("[overlord-merge] #1 {MERGE_REPO}#5 needs you")
    );
    assert_eq!(sent[1].0, "Ann");
    assert_eq!(head(&sent[1]), "[fix] task link: every pull request merged");
    assert!(sent[0].1.contains("\nfrom overlord\n"));
    let text = body(&sent[0]);
    assert!(
        text.starts_with(
            "Orch could not be told (rpc Orch is not running): overlord starts or restarts it on its next pass."
        ),
        "{text}"
    );
    assert!(text.contains("Never call it yourself."), "{text}");
    assert!(
        text.ends_with(&format!(
            "slot #1 (`{MERGE_REPO}#5`) merged under its call: its base is free; only a base whose latest finished run is red holds the next call."
        )),
        "{text}"
    );
}

#[tokio::test]
async fn a_head_that_moved_is_recorded_and_its_review_asked_though_its_notice_is_refused() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN",
                "title": "fix: x",
                "headRefOid": HEAD_B,
                "headRefName": "fix",
                "baseRefName": "main",
            })
            .to_string(),
        ),
    );
    let asked = |sha: &str| -> i64 {
        fx.db()
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM review_requests WHERE pr=5 AND sha=?1",
                [sha],
                |r| r.get(0),
            )
            .unwrap()
    };
    let mut pass = SlotsPass::new(fx.exec());
    fx.told.fail_next("rpc Lead is not running");
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).head_sha, HEAD_B);
    assert_eq!(asked(HEAD_B), 1);
    // Asked once: the next round finds it asked, and tells nothing more.
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(asked(HEAD_B), 1);
    none(&fx.told.sent());
}

/// A unified diff of one changed line in `src/a.rs`, at `hunk`, reading `line`.
fn one_line_diff(hunk: &str, line: &str) -> String {
    format!(
        "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n{hunk}\n ctx\n-old\n+{line}\n"
    )
}

/// `gh pr view` of an open `#5` on `head` whose checks are `checks`, `(name, state)` each; a `PENDING` state is a
/// running check. Every `detailsUrl` links off Actions, so no log is read.
fn open_with_checks(head: &str, checks: &[(&str, &str)]) -> Ran {
    let rollup: Vec<Value> = checks
        .iter()
        .map(|(name, state)| {
            json!({
                "name": name,
                "status": if *state == "PENDING" { "IN_PROGRESS" } else { "COMPLETED" },
                "conclusion": (*state != "PENDING").then_some(*state),
                "detailsUrl": "https://ci.example/repos/1/pipeline/9",
            })
        })
        .collect();
    Ran::ok(
        json!({
            "state": "OPEN", "title": "fix: x", "headRefOid": head, "headRefName": "fix", "baseRefName": "main",
            "statusCheckRollup": rollup,
        })
        .to_string(),
    )
}

#[tokio::test]
async fn a_ready_slot_whose_head_turns_red_goes_back_to_preparing_and_its_session_is_told_once() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "FAILURE"), ("pr / web", "SUCCESS")]),
    );
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(slot.head_sha, HEAD_A, "the head did not move");
    assert_eq!(slot.note.as_deref(), Some("CI red on aaaaaaa: rust"));
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 1);
    let sent = fx.told.sent();
    assert_eq!(
        sent.len(),
        2,
        "its session, then the orchestrator: {sent:?}"
    );
    assert_eq!(sent[0].0, "Ann");
    assert_eq!(sent[1].0, "Orch");
    assert_eq!(
        head(&sent[0]),
        "[fix] task link: alice-dev/minutier#5 check red: rust"
    );
    assert!(
        body(&sent[0]).starts_with(
            "rust failed on the head aaaaaaa of your pull request `alice-dev/minutier#5` (slot #1). Fixing it \
             comes before anything else"
        ),
        "{sent:?}"
    );
    // Preparing now: the next rounds find nothing to settle and tell nothing more.
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(fx.told.sent().len(), 2);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 1);
}

#[tokio::test]
async fn a_cancelled_run_beside_its_passing_replacement_on_the_head_tells_nothing_and_reads_green()
{
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(
            HEAD_A,
            &[
                ("pr / changes", "CANCELLED"),
                ("pr / rust", "CANCELLED"),
                ("pr / leaks", "CANCELLED"),
                ("pr / changes", "SUCCESS"),
                ("pr / rust", "SUCCESS"),
                ("pr / leaks", "SUCCESS"),
            ],
        ),
    );
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    assert_eq!(fx.told.sent(), Vec::new(), "no check-red notice");
    assert!(
        matches!(
            crate::merge::ci::head_checks(&fx.db(), KEY, MERGE_REPO, 5, HEAD_A, T0).unwrap(),
            crate::merge::ci::HeadChecks::Green { .. }
        ),
        "the replacement run answers for the head"
    );
}

#[tokio::test]
async fn a_head_whose_only_run_was_cancelled_is_running_not_red() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(
            HEAD_A,
            &[("pr / rust", "CANCELLED"), ("pr / web", "SUCCESS")],
        ),
    );
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    assert_eq!(fx.told.sent(), Vec::new(), "no check-red notice");
    assert_eq!(
        crate::merge::ci::head_checks(&fx.db(), KEY, MERGE_REPO, 5, HEAD_A, T0).unwrap(),
        crate::merge::ci::HeadChecks::Running
    );
}

#[tokio::test]
async fn a_slot_marked_ready_over_its_red_checks_stays_ready_on_that_head() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.sql(&format!(
        "UPDATE merge_slot SET ci_override_head='{HEAD_A}', ci_override_checks='[\"rust\"]' WHERE workspace='{KEY}'"
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "FAILURE")]),
    );
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    assert_eq!(
        count_events(&fx.db(), KEY, 1, crate::merge::ci_red::TOLD).unwrap(),
        0,
        "a check the override covers wakes nobody"
    );
    assert!(
        matches!(
            crate::merge::ci::head_checks(&fx.db(), KEY, MERGE_REPO, 5, HEAD_A, T0).unwrap(),
            crate::merge::ci::HeadChecks::Green { .. }
        ),
        "its review is not held back"
    );
}

#[tokio::test]
async fn another_check_turning_red_demotes_a_slot_marked_ready_over_the_first() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.sql(&format!(
        "UPDATE merge_slot SET ci_override_head='{HEAD_A}', ci_override_checks='[\"rust\"]' WHERE workspace='{KEY}'"
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "FAILURE"), ("pr / web", "FAILURE")]),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(
        slot.note.as_deref(),
        Some("CI red on aaaaaaa: web"),
        "only the check the override did not cover"
    );
}

#[tokio::test]
async fn a_ready_slot_whose_checks_are_green_or_still_running_stays_ready() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "PENDING"), ("pr / web", "SUCCESS")]),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
}

/// The `[merge] CI red` notices the orchestrator `Orch` was sent, by header line.
fn ci_red_heads(fx: &Fx) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|n| n.0 == "Orch" && head(n).contains(" CI red "))
        .map(|n| head(n).to_owned())
        .collect()
}

fn ci_red_head(head: &str, check: &str) -> String {
    format!(
        "[merge] #1 CI red {MERGE_REPO}#5 head {head}: {check} https://ci.example/repos/1/pipeline/9"
    )
}

#[tokio::test]
async fn a_check_red_on_a_live_slots_head_tells_the_orchestrator_once_per_head_and_check() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    let round = |checks: &[(&str, &str)], head: &str| {
        fx.exec.on("gh pr view", open_with_checks(head, checks));
        async { SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap() }
    };
    round(&[("pr / rust", "FAILURE"), ("pr / web", "PENDING")], HEAD_A).await;
    assert_eq!(ci_red_heads(&fx), [ci_red_head(HEAD_A, "rust")]);
    let notice = fx
        .told
        .sent()
        .into_iter()
        .find(|n| head(n).contains(" CI red "))
        .unwrap();
    let text = body(&notice);
    for part in [
        "rust failed on the head aaaaaaa of slot #1 (`alice-dev/minutier#5`, held by Ann). Its holder was told the failure below",
        "Its log was not read: its check links no Actions run.",
        r#""notice":"ci-red","version":1,"on":"pr","slot":1,"pr":5"#,
    ] {
        assert!(text.contains(part), "{part:?} not in\n{text}");
    }

    // The same red check, a re-run of it red again, and the other check still running: nothing more.
    round(&[("pr / rust", "FAILURE"), ("pr / web", "PENDING")], HEAD_A).await;
    round(&[("pr / rust", "PENDING"), ("pr / web", "PENDING")], HEAD_A).await;
    round(&[("pr / rust", "FAILURE"), ("pr / web", "SUCCESS")], HEAD_A).await;
    assert_eq!(ci_red_heads(&fx).len(), 1, "{:?}", ci_red_heads(&fx));

    // Another check turning red on that head is told, once.
    round(&[("pr / rust", "FAILURE"), ("pr / web", "ERROR")], HEAD_A).await;
    round(&[("pr / rust", "FAILURE"), ("pr / web", "ERROR")], HEAD_A).await;
    assert_eq!(
        ci_red_heads(&fx),
        [ci_red_head(HEAD_A, "rust"), ci_red_head(HEAD_A, "web")]
    );

    // A new head starts over.
    round(&[("pr / rust", "FAILURE")], HEAD_B).await;
    assert_eq!(
        ci_red_heads(&fx).last().unwrap(),
        &ci_red_head(HEAD_B, "rust")
    );
    assert_eq!(ci_red_heads(&fx).len(), 3);
    assert_eq!(
        count_events(&fx.db(), KEY, 1, crate::merge::ci_red::TOLD).unwrap(),
        3
    );
    let holder: Vec<String> = fx
        .told
        .sent()
        .iter()
        .filter(|n| n.0 == "Ann")
        .map(|n| head(n).to_owned())
        .collect();
    assert_eq!(
        holder,
        [
            "[fix] task link: alice-dev/minutier#5 check red: rust",
            "[fix] task link: alice-dev/minutier#5 check red: web",
            "[fix] task link: alice-dev/minutier#5 check red: rust",
        ],
        "its holder hears each (head, check) once too"
    );
}

#[tokio::test]
async fn green_or_running_checks_tell_the_orchestrator_nothing() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "PENDING"), ("pr / web", "SUCCESS")]),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert!(ci_red_heads(&fx).is_empty(), "{:?}", fx.told.sent());
}

#[tokio::test]
async fn with_no_orchestrator_a_red_check_is_told_to_the_main_session_once() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "FAILURE")]),
    );
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();
    let sent: Vec<_> = fx
        .told
        .sent()
        .into_iter()
        .filter(|n| n.0 != "Ann")
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Lead");
    assert_eq!(
        head(&sent[0]),
        format!(
            "[overlord-merge] #1 CI red {MERGE_REPO}#5 head {HEAD_A}: rust \
             https://ci.example/repos/1/pipeline/9 needs you"
        )
    );
}

#[tokio::test]
async fn the_slot_pass_records_the_red_checks_and_since_when_until_the_head_is_green() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "FAILURE")]),
    );
    fx.at(T0 + 100.0);
    let mut pass = SlotsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    fx.at(T0 + 400.0);
    pass.run(&fx.swarm).await.unwrap();
    let recorded = slot_ci(&fx.db(), KEY, 1).unwrap().unwrap();
    assert_eq!(recorded.red_on(HEAD_A).len(), 1);
    assert_eq!(
        recorded.red_since,
        Some(T0 + 100.0),
        "red since the first read"
    );
    assert_eq!(
        merge_slot_now(&fx).state,
        SlotState::Preparing,
        "only a ready slot goes back"
    );

    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_A, &[("pr / rust", "SUCCESS")]),
    );
    fx.at(T0 + 500.0);
    pass.run(&fx.swarm).await.unwrap();
    let recorded = slot_ci(&fx.db(), KEY, 1).unwrap().unwrap();
    assert_eq!(recorded.red_on(HEAD_A), []);
    assert_eq!(recorded.red_since, None);
}

/// The commit `HEAD_B` sits on: the base moved from `HEAD_A`'s base point to it.
const ONTO: &str = "0000000000000000000000000000000000000001";

/// `#5` ready on `HEAD_A`, its diff read, approved by Rev; GitHub now reads its head as `HEAD_B` with `new_diff`, based
/// on `ONTO`, which changed `base_change` since `HEAD_A`'s base point.
fn rebased(fx: &Fx, new_diff: &str, base_change: &str) {
    merge_slot(fx, "ready");
    orchestrator(fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    let old_diff = one_line_diff("@@ -1,2 +1,2 @@", "new");
    let read = crate::merge::facts::parse_diff(&old_diff);
    crate::merge::facts::save_head_facts(&fx.db(), KEY, MERGE_REPO, 5, HEAD_A, &read, &[], T0)
        .unwrap();
    fx.exec
        .on(&format!("compare/{ONTO}...{HEAD_A}"), Ran::ok(old_diff));
    fx.exec.on(
        &format!("compare/{HEAD_A}...{ONTO}"),
        Ran::ok(base_change.to_owned()),
    );
    fx.sql(&format!(
        "UPDATE merge_slot SET reviewer='Rev' WHERE pr=5;
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 5, '{HEAD_A}', 'Rev', 'approved', 'ok', {T0});"
    ));
    fx.exec.on(
        &format!("compare/main...{HEAD_B}"),
        Ran::ok(new_diff.to_owned()),
    );
    fx.exec.on(
        &format!("compare/main...{HEAD_B} --jq .merge_base_commit.sha"),
        Ran::ok(format!("{ONTO}\n")),
    );
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_B, &[("pr / rust", "SUCCESS")]),
    );
}

/// What the base changed far from the PR's line: another file.
fn elsewhere() -> String {
    "diff --git a/src/b.rs b/src/b.rs\n--- a/src/b.rs\n+++ b/src/b.rs\n@@ -1 +1 @@\n-x\n+y\n"
        .to_owned()
}

fn asked_on(fx: &Fx, sha: &str) -> i64 {
    fx.db()
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM review_requests WHERE pr=5 AND sha=?1",
            [sha],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn a_rebase_that_leaves_the_patch_alone_keeps_the_verdict_and_tells_the_orchestrator_so() {
    let fx = Fx::new();
    // The base moved under the PR: the hunk sits elsewhere, the change is the same.
    let base_change = format!(
        "{}{}",
        elsewhere(),
        "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -10,0 +11 @@\n+added\n"
    );
    rebased(
        &fx,
        &one_line_diff("@@ -40,2 +40,2 @@ fn moved()", "new"),
        &base_change,
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).head_sha, HEAD_B);
    assert_eq!(asked_on(&fx, HEAD_B), 0, "no new review is asked");
    let sent = fx.told.sent();
    let moved = sent.iter().find(|s| s.1.contains("head moved")).unwrap();
    assert!(
        moved.1.contains("its approving verdict stands"),
        "{moved:?}"
    );
}

#[tokio::test]
async fn a_push_that_changes_the_patch_asks_a_new_review() {
    let fx = Fx::new();
    rebased(
        &fx,
        &one_line_diff("@@ -1,2 +1,2 @@", "newer"),
        &elsewhere(),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(asked_on(&fx, HEAD_B), 1);
    let sent = fx.told.sent();
    let moved = sent.iter().find(|s| s.1.contains("head moved")).unwrap();
    assert!(moved.1.contains("its review is asked again"), "{moved:?}");
}

#[tokio::test]
async fn a_rebase_that_met_the_bases_change_asks_a_new_review_though_the_patch_is_the_same() {
    let fx = Fx::new();
    // The base changed the line just above the PR's: git stops on that conflict, and the hand that resolved it left
    // the PR's own lines as they were.
    let adjacent = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n-ctx\n+context\n old\n";
    rebased(&fx, &one_line_diff("@@ -1,2 +1,2 @@", "new"), adjacent);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(asked_on(&fx, HEAD_B), 1);
    let sent = fx.told.sent();
    let moved = sent.iter().find(|s| s.1.contains("head moved")).unwrap();
    assert!(moved.1.contains("its review is asked again"), "{moved:?}");
}

#[tokio::test]
async fn a_same_patch_whose_base_cannot_be_diffed_asks_a_new_review() {
    let fx = Fx::new();
    rebased(&fx, &one_line_diff("@@ -1,2 +1,2 @@", "new"), &elsewhere());
    fx.exec
        .on(&format!("compare/{HEAD_A}...{ONTO}"), Ran::code(1));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(asked_on(&fx, HEAD_B), 1);
    assert!(
        crate::merge::facts::head_facts(&fx.db(), KEY, MERGE_REPO, 5, HEAD_B)
            .unwrap()
            .is_some(),
        "its files and lines are kept all the same"
    );
}

#[tokio::test]
async fn an_approved_head_pushed_with_a_new_patch_is_asked_and_handed_to_an_idle_reviewer_in_the_same_pass()
 {
    let fx = Fx::new();
    rebased(
        &fx,
        &one_line_diff("@@ -1,2 +1,2 @@", "newer"),
        &elsewhere(),
    );
    fx.sql(&format!(
        "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts)
         VALUES ('reviewer', '{KEY}', '1', 'Pool', 'pane-1', {T0}, {T0})"
    ));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let (state, reviewer, delta_from): (String, Option<String>, Option<String>) = fx
        .db()
        .conn()
        .query_row(
            "SELECT state, reviewer, delta_from FROM review_requests WHERE pr=5 AND sha=?1",
            [HEAD_B],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), reviewer.as_deref()),
        ("assigned", Some("Pool"))
    );
    assert_eq!(
        delta_from.as_deref(),
        Some(HEAD_A),
        "a new patch after an approval is reviewed from the approved head"
    );
    assert!(
        fx.told.sent().iter().any(|(to, _)| to == "Pool"),
        "{:?}",
        fx.told.sent()
    );
}

/// `#5` merged ahead of its review, then Rev's verdict on its head: `changes`, `severe` or not.
fn merged_before_review(fx: &Fx, severe: bool) {
    merge_slot(fx, "merged");
    fx.sql(&format!(
        "UPDATE merge_slot SET async_review=1, reviewer='Rev' WHERE pr=5;
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts, severe)
           VALUES ('{KEY}', '{MERGE_REPO}', 5, '{HEAD_A}', 'Rev', 'changes', 'drops a row at a.rs:3', {T0}, {});",
        i32::from(severe)
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
}

#[tokio::test]
async fn a_changes_verdict_after_a_merge_ahead_of_review_opens_a_follow_up_ticket_for_its_session()
{
    let fx = Fx::new();
    merged_before_review(&fx, false);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let follow = tickets::get(&fx.db(), KEY, "fix-review-pr5").unwrap();
    assert_eq!(follow.session.as_deref(), Some("Ann"));
    assert!(
        follow.body.contains("drops a row at a.rs:3"),
        "{}",
        follow.body
    );
    assert!(merge_slot_now(&fx).async_settled_ts.is_some());
    let sent = fx.told.sent();
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Ann" && text.contains("task `fix-review-pr5`")),
        "{sent:?}"
    );
    none(&fx.exec.calls("graphql"));
    // Acted on once.
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(fx.told.sent().len(), sent.len());
}

#[tokio::test]
async fn a_severe_late_verdict_also_opens_a_revert_and_goes_to_the_main_session_when_the_session_is_gone()
 {
    let fx = Fx::new();
    merged_before_review(&fx, true);
    fx.sql(&format!(
        "UPDATE sessions SET retired_ts={T0} WHERE workspace='{KEY}' AND name='Ann'"
    ));
    fx.exec.on("--json id", Ran::ok("PR_node5\n"));
    fx.exec.on(
        "graphql",
        Ran::ok(
            json!({"data": {"revertPullRequest": {"revertPullRequest": {"number": 6, "url": "https://github.com/alice-dev/minutier/pull/6"}}}})
                .to_string(),
        ),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let follow = tickets::get(&fx.db(), KEY, "fix-review-pr5").unwrap();
    assert_eq!(follow.session, None, "the main session assigns it");
    assert!(
        follow
            .body
            .contains("https://github.com/alice-dev/minutier/pull/6"),
        "{}",
        follow.body
    );
    let sent = fx.told.sent();
    assert!(
        sent.iter().any(|(to, text)| to == "Lead"
            && text.contains("needs a follow-up")
            && text.contains("(severe)")),
        "{sent:?}"
    );
    assert_eq!(fx.exec.calls("graphql").len(), 1);
}

// ── merge trains: the pass settles what a train carried ───────────────────────────────────────────────────────────

/// Train `MERGE_REPO#30` (Ann's slot #1 for her ticket `fix`, in `train_state`) carrying slot #2 (#5, Bob's `one`, on
/// `HEAD_A`) and slot #3 (#6, Ann's, on `HEAD_B`), both ready, with the orchestrator running.
fn train_of_two(fx: &Fx, train_state: &str) {
    crate::store::stored::store_value(&fx.db(), KEY, "github.accounts", "alice-dev=octocat", T0)
        .unwrap();
    fx.session("Ann");
    fx.session("Bob");
    orchestrator(fx);
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, session, created_ts)
           VALUES ('{KEY}', 'fix', '', 'Ann', {T0}), ('{KEY}', 'one', '', 'Bob', {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, called_ts,
                                 expires_ts, phase_ts, updated_ts)
           VALUES ('{KEY}', 1, '{MERGE_REPO}', 30, 'main', 'fix', 'Ann', '{HEAD_A}', '{train_state}', {T0}, {T0}, {},
                   {T0}, {T0});
         INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, phase_ts,
                                 updated_ts)
           VALUES ('{KEY}', 2, '{MERGE_REPO}', 5, 'main', 'one', 'Bob', '{HEAD_A}', 'ready', {T0}, {T0}, {T0}),
                  ('{KEY}', 3, '{MERGE_REPO}', 6, 'main', 'fix', 'Ann', '{HEAD_B}', 'ready', {T0}, {T0}, {T0});
         INSERT INTO merge_train (id, workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts)
           VALUES (1, '{KEY}', '{MERGE_REPO}', 'main', 'Ann', 'live', 30, 1, {T0}, {T0});
         INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 1, 2, 1, '{HEAD_A}', {T0}),
                  ('{KEY}', '{MERGE_REPO}', 1, 3, 2, '{HEAD_B}', {T0});",
        T0 + 3600.0
    ));
    fx.exec.on("gh auth token", Ran::ok("token"));
}

/// The merged train's commit changes `f`'s line `x` to `y`; every carried pull request changes it to `z`: no carriage's
/// patch is in the merge, so a `diverged` comparison leaves it behind.
fn patches_differ(fx: &Fx) {
    fx.exec.on(
        "commits/",
        Ran::ok("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-x\n+y\n"),
    );
    fx.exec.on(
        "pulls/",
        Ran::ok("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-x\n+z\n"),
    );
}

/// What `gh pr view <pr> --repo` answers: `state` on `head`, merged as `merge` when it has.
fn on_pr(fx: &Fx, pr: i64, state: &str, head: &str, merge: Option<&str>) {
    fx.exec.on(
        &format!("gh pr view {pr} --repo"),
        Ran::ok(
            json!({
                "state": state,
                "title": format!("fix: pull request {pr}"),
                "headRefOid": head,
                "headRefName": format!("pr-{pr}"),
                "baseRefName": "main",
                "mergeCommit": merge.map(|oid| json!({ "oid": oid })),
            })
            .to_string(),
        ),
    );
}

/// The newest slot that held `MERGE_REPO#pr`, live or settled.
fn slot_with_pr(fx: &Fx, pr: i64) -> Slot {
    newest_slot_of_pr(&fx.db(), KEY, MERGE_REPO, pr)
        .unwrap()
        .unwrap()
}

fn events_of(fx: &Fx, pr: i64) -> Vec<(String, String)> {
    let db = fx.db();
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT e.kind, e.detail FROM merge_event e
               JOIN merge_slot s ON s.workspace = e.workspace AND s.slot_no = e.slot_no
              WHERE s.pr=? ORDER BY e.id",
        )
        .unwrap();
    stmt.query_map([pr], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn a_train_that_merged_closes_what_it_carried_on_github_and_their_tickets_merge_with_it() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    fx.exec.on("compare/", Ran::ok("ahead"));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 30).state, SlotState::Merged);
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Merged, "#{pr}");
        assert!(
            events_of(&fx, pr)
                .contains(&("merged-in-train".to_owned(), format!("{MERGE_REPO}#30 m30"))),
            "{:?}",
            events_of(&fx, pr)
        );
        assert_eq!(
            fx.exec
                .calls(&format!(
                    "gh pr close {pr} --repo {MERGE_REPO} --comment Merged in #30"
                ))
                .len(),
            1
        );
    }
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
    // The orchestrator hears of the train's merge, and that overlord closes what it carried.
    let sent = fx.told.sent();
    assert!(
        sent.iter().any(|(to, text)| to == "Orch"
            && text.contains("It carried #5, #6: overlord closes each with \"Merged in #30\"")),
        "{sent:?}"
    );
    // A later round closes nothing twice.
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(fx.exec.calls("gh pr close").len(), 2);
}

#[tokio::test]
async fn a_close_github_refuses_is_tried_again_and_the_ticket_merges_once_it_closed() {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "CLOSED", HEAD_B, None);
    fx.exec.on("compare/", Ran::ok("identical"));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(
        slot_with_pr(&fx, 5).state,
        SlotState::Ready,
        "its close failed"
    );
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Merged);
    assert_eq!(
        crate::merge::train::active_members(&fx.db(), KEY)
            .unwrap()
            .len(),
        1
    );
    fx.exec.on("gh pr close", Ran::ok(""));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Merged);
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
    assert_eq!(fx.exec.calls("gh pr close 5 ").len(), 2);
    none(&fx.exec.calls("gh pr close 6 "));
}

#[tokio::test]
async fn a_retried_close_checks_the_head_again_and_a_closed_pull_request_the_train_lacks_is_never_merged()
 {
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "CLOSED", HEAD_C, None);
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec
        .on(&format!("compare/{HEAD_C}"), Ran::ok("diverged"));
    patches_differ(&fx);
    // The first close fails; before the next round #5 gets a commit the train lacks.
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    // #6 was closed unmerged on a head the train never held: closed outside, no merged-in-train event.
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Cancelled);
    assert!(
        !events_of(&fx, 6)
            .iter()
            .any(|(kind, _)| kind == "merged-in-train"),
        "{:?}",
        events_of(&fx, 6)
    );
    on_pr(&fx, 5, "OPEN", HEAD_C, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    assert_eq!(
        fx.exec.calls("gh pr close 5 ").len(),
        1,
        "only the failed try"
    );
    none(&fx.exec.calls("gh pr close 6 "));
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
}

const HEAD_C: &str = "cccccccccccccccccccccccccccccccccccccccc";

#[tokio::test]
async fn a_carried_pull_request_with_new_commits_is_told_once_and_left_open_when_its_train_merges()
{
    let fx = Fx::new();
    train_of_two(&fx, "called");
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec
        .on(&format!("compare/{HEAD_C}"), Ran::ok("diverged"));
    patches_differ(&fx);
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_C, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let sent = fx.told.sent();
    let to = |who: &str| sent.iter().filter(|(t, _)| t == who).count();
    assert_eq!((to("Ann"), to("Orch")), (1, 1), "{sent:?}");
    assert!(
        sent.iter().any(|(t, text)| t == "Ann"
            && text.contains("`merge_train_drop`")
            && text.contains("ccccccc")),
        "{sent:?}"
    );
    // The train merges without #5's new commits: #5 stays open, ready again; #6 is closed with the train.
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    fx.exec.on("gh pr close", Ran::ok(""));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    let five = slot_with_pr(&fx, 5);
    assert_eq!(five.state, SlotState::Ready);
    none(&fx.exec.calls("gh pr close 5 "));
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Merged);
    assert!(
        fx.told
            .sent()
            .iter()
            .any(|(t, text)| t == "Bob" && text.contains("stays open")),
        "{:?}",
        fx.told.sent()
    );
}

#[tokio::test]
async fn a_carried_pull_request_whose_head_the_train_does_not_hold_is_never_closed_as_merged() {
    // Its recorded head is current, but the train branch never took it: GitHub's comparison, not the record, decides.
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    fx.exec.on("compare/", Ran::ok("ahead"));
    fx.exec
        .on(&format!("compare/{HEAD_B}"), Ran::ok("diverged"));
    patches_differ(&fx);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Merged);
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Ready);
    assert_eq!(fx.exec.calls("gh pr close 5 ").len(), 1);
    none(&fx.exec.calls("gh pr close 6 "));
    // A comparison GitHub cannot answer closes nothing and is asked again next round.
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    none(&fx.exec.calls("gh pr close"));
}

/// Train PR #30 landed as squash `m30`: GitHub compares each carried head against the train's head as `diverged`, yet
/// the squash changes every line the carried pull requests change. Both carriages are closed as merged in the train, each
/// records the commit that landed it, and neither is ready again.
#[tokio::test]
async fn a_train_merged_by_squash_lands_its_carried_pull_requests_by_patch_and_never_requeues_them()
{
    let fx = Fx::new();
    train_of_two(&fx, "called");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    fx.exec.on("compare/", Ran::ok("diverged"));
    let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-x\n+y\n";
    fx.exec.on(
        "commits/m30",
        Ran::ok(format!(
            "{diff}diff --git a/g b/g\n--- a/g\n+++ b/g\n@@ -1 +1 @@\n-p\n+q\n"
        )),
    );
    fx.exec.on("pulls/5", Ran::ok(diff));
    fx.exec.on(
        "pulls/6",
        Ran::ok("diff --git a/g b/g\n--- a/g\n+++ b/g\n@@ -1 +1 @@\n-p\n+q\n"),
    );
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Merged, "#{pr}");
        assert_eq!(
            crate::merge::train::landed_member(&fx.db(), KEY, MERGE_REPO, pr)
                .unwrap()
                .map(|(train, sha, _)| (train, sha)),
            Some((Some(30), "m30".to_owned())),
            "#{pr}"
        );
        assert!(
            !events_of(&fx, pr)
                .iter()
                .any(|(kind, _)| kind == "left-behind"),
            "#{pr}: {:?}",
            events_of(&fx, pr)
        );
    }
    assert_eq!(fx.exec.calls("gh pr close").len(), 2);
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
    // A later round finds nothing to settle: no carried slot is ready again.
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Merged, "#{pr}");
    }
}

#[tokio::test]
async fn a_train_whose_call_ended_and_whose_pull_request_then_merged_or_closed_settles_what_it_carried()
 {
    let fx = Fx::new();
    train_of_two(&fx, "expired");
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    fx.exec.on("gh pr close", Ran::ok(""));
    fx.exec.on("compare/", Ran::ok("ahead"));
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Merged, "#{pr}");
    }
    assert_eq!(fx.exec.calls("gh pr close").len(), 2);

    let fx = Fx::new();
    train_of_two(&fx, "expired");
    on_pr(&fx, 30, "CLOSED", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Ready, "#{pr}");
    }
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
}

#[tokio::test]
async fn a_train_closed_unmerged_returns_its_pull_requests_to_the_queue_and_tells_their_sessions() {
    let fx = Fx::new();
    train_of_two(&fx, "ready");
    on_pr(&fx, 30, "CLOSED", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::new(fx.exec()).run(&fx.swarm).await.unwrap();
    assert_eq!(slot_with_pr(&fx, 30).state, SlotState::Cancelled);
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Ready, "#{pr}");
    }
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
    let sent = fx.told.sent();
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Orch" && text.contains("It carried #5, #6")),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Bob" && text.contains("ready again on its own head")),
        "{sent:?}"
    );
    none(&fx.exec.calls("gh pr close"));
}

#[tokio::test]
async fn a_wait_on_a_pull_request_merged_in_a_train_is_released_though_github_shows_it_closed() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.sql(&format!(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES ('{KEY}', 1, 'o/r', 'main', 7, 'a', 'Ann', 'h', 'merged', {T0}, {T0});
         INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
         VALUES ('{KEY}', 1, {T0}, 'merged-in-train', 'o/r#30 {MERGE}')"
    ));
    fx.exec.on("gh pr view", Ran::ok(pr_json("CLOSED")));
    assert_eq!(release(&fx, T0 + 10.0).await.released, strings(&["a"]));
    assert!(body(&fx.told.sent()[0]).contains("- o/r#7 merged (67516a8)"));
}
