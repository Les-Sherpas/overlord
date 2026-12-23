//! The daemon's boot-loop passes over the light ticket model, ported from the TS swarm suites (reconcile, idle,
//! alerts, checkout guard, PR facts) and the link reconcile pass: `reconcile` (the broken-stop cards and the gate),
//! `wake` (the idle session's nudge), `alert` (the main session told once per episode),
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
use crate::vigie::config as vigie_config;
use crate::vigie::reconcile::LinksPass;
use overlord_core::exec::{Call, CallEnv, Exec, Ran};
use overlord_core::state::{StateDir, iso};
use overlord_core::{Clock, Error, FakeClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};
use tokio::sync::oneshot;

mod auto_ready;
mod callable;
mod head_review;
mod land;
mod pass_wiring;
mod rebase_needed;
mod sequenced;
mod train_edge;

const KEY: &str = "/test/passes";
const T0: f64 = 1_800_000_000.0;

/// The session host: one home per session, named after it, its agent child running and idle unless set otherwise.
#[derive(Debug, Default)]
struct Host {
    panes: Mutex<BTreeMap<String, SessionPane>>,
    models: Mutex<BTreeMap<String, SessionModel>>,
    log: Mutex<Vec<String>>,
    /// The session host does not answer `status`.
    down: Mutex<bool>,
    pause_status: Mutex<Option<StatusPause>>,
}

#[derive(Debug)]
struct StatusPause {
    entered: oneshot::Sender<()>,
    resume: oneshot::Receiver<()>,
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
        let pause = self.pause_status.lock().unwrap().take();
        Box::pin(async move {
            if let Some(StatusPause { entered, resume }) = pause {
                entered.send(()).unwrap();
                resume.await.unwrap();
            }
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
    fn switch_model<'a>(
        &'a self,
        _pane: &'a str,
        _want: &'a SessionModel,
    ) -> BoxFuture<'a, SessionModel> {
        unused()
    }
    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>> {
        let model = self.models.lock().unwrap().get(pane).cloned();
        Box::pin(async move { Ok(model) })
    }
    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.log.lock().unwrap().push(format!("fresh {pane}"));
        Box::pin(async move { Ok(format!("/s/{pane}.jsonl.fresh")) })
    }
}

/// `git` and `gh`: the first rule whose text the command line contains, else exit 1. Rules change between passes. A
/// REST read of pull requests (`merge::gh_rest`) is answered from the per-command rules (`rest_fake::PrSource`), as
/// GitHub would answer both from the same pull requests.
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
}

/// The REST reads (`merge::gh_rest`) answered from the per-command rules: a pull request from `gh pr view <n> --repo
/// <repo>`, a branch's from `gh pr list --repo <repo> --head <branch>`, the open list from `gh pr list --repo <repo>
/// --state open` (failing when that rule fails), the checks of a head from the `gh pr view` rule showing it, the
/// repository's id from a `repo-id <repo>` rule (404 when none answers).
impl crate::tests::rest_fake::PrSource for Script {
    fn view(&self, repo: &str, number: i64) -> Option<Value> {
        self.answer(&format!("gh pr view {number} --repo {repo} --json"))
            .filter(|ran| ran.code == 0)
            .and_then(|ran| serde_json::from_str(&ran.out).ok())
    }
    fn on_branch(&self, repo: &str, branch: &str) -> Vec<Value> {
        self.answer(&format!("gh pr list --repo {repo} --head {branch} "))
            .filter(|ran| ran.code == 0)
            .and_then(|ran| serde_json::from_str::<Value>(&ran.out).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }
    fn open(&self, repo: &str) -> Option<Vec<Value>> {
        self.answer(&format!("gh pr list --repo {repo} --state open"))
            .filter(|ran| ran.code == 0)
            .map(|ran| {
                serde_json::from_str::<Value>(&ran.out)
                    .ok()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.get("headRefName").is_some())
                    .collect()
            })
    }
    fn every_view(&self) -> Vec<Value> {
        self.rules
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, ran)| c.contains("pr view") && ran.code == 0)
            .filter_map(|(_, ran)| serde_json::from_str(&ran.out).ok())
            .collect()
    }
    fn repo(&self, repo: &str) -> Option<Value> {
        self.answer(&format!("repo-id {repo}"))
            .filter(|ran| ran.code == 0)
            .and_then(|ran| serde_json::from_str::<Value>(&ran.out).ok())
            .map(|id| json!({ "id": id }))
    }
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
        // A rule naming a REST read (`--include …`) answers it as written; any other REST read is answered from the
        // per-command rules, never from a broad one (`pulls/`) meant for a diff.
        if let Some(path) = crate::tests::rest_fake::rest_get_path(&call.argv) {
            if let Some(ran) = self
                .rules
                .lock()
                .unwrap()
                .iter()
                .find(|(c, _)| c.contains("--include") && line.contains(c.as_str()))
                .map(|(_, ran)| ran.clone())
            {
                return ran;
            }
            if let Some(ran) = crate::tests::rest_fake::rest_answer(path, self) {
                return ran;
            }
        }
        if let Some(ran) = self.answer(&line) {
            return ran;
        }
        // The ready gate's CI read of a base (`gh::base_ci_evidence`): unless a test answers it, every repository runs
        // CI (`.github/workflows` on its base).
        if line.starts_with("gh api graphql") && line.contains("history(first: $n)") {
            return Ran::ok(
                json!({ "data": { "repository": {
                    "actions": { "oid": "w1" },
                    "ref": { "target": { "history": { "nodes": [] } } }
                } } })
                .to_string(),
            );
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
    move_error: Mutex<Option<Error>>,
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
    fn tell<'a>(
        &'a self,
        session: &'a str,
        slug: &'a str,
        _subject: &'a str,
        body: &'a str,
    ) -> BoxFuture<'a, ()> {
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
        let error = self.move_error.lock().unwrap().take();
        Box::pin(async move { error.map_or(Ok(()), Err) })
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
        let fx = Fx {
            world,
            clock,
            host,
            told,
            exec: Arc::new(Script::default()),
            ladder: Ladder::default(),
            swarm,
        };
        fx.no_ecluse_file();
        fx
    }

    /// No repository has écluse's file on its default branch, so Overlord lands it: what a fixture says unless a test
    /// puts a repository in écluse's label lane. A rule a test adds later that `gh api repos/<repo>` calls match
    /// would answer that read too, so such a test says it again.
    fn no_ecluse_file(&self) {
        self.exec.on(
            "contents/.github/ecluse.toml",
            Ran::code(1).with_err("gh: Not Found (HTTP 404)"),
        );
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
    fx.host.models.lock().unwrap().insert(
        "Ann".to_owned(),
        SessionModel {
            model: "p/worker".to_owned(),
            thinking: Some("high".to_owned()),
        },
    );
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
async fn with_auto_close_on_a_ticket_whose_pull_requests_all_merged_is_a_done_not_an_undeclared_stop()
 {
    let (fx, _file) = gate_fx(T0 + 100.0);
    crate::store::stored::store_value(
        &fx.db(),
        KEY,
        crate::config::stored::AUTO_CLOSE_SETTING,
        "on",
        T0,
    )
    .unwrap();
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
         VALUES ('{KEY}', 'a', 'o/a', 7, 'merged', 'branch', 0)"
    ));
    fx.gate(T0 + 400.0).await;
    none(&fx.cards("a"));
}

/// `subjects.auto-close` off (the default): a merge is not done. The session that stops after it without closing its
/// ticket or declaring what it waits on is told to, so it never sits idle on an open merged ticket.
#[tokio::test]
async fn with_auto_close_off_a_merged_ticket_left_unclosed_is_an_undeclared_stop() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.sql(&format!(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
         VALUES ('{KEY}', 'a', 'o/a', 7, 'merged', 'branch', 0)"
    ));
    fx.gate(T0 + 400.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    let log = fx.ladder.log();
    assert!(
        log.last().is_some_and(|l| l.contains("`subject_close`")),
        "{log:?}"
    );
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
    assert_eq!(over.back, "p/worker");
    assert_eq!(over.back_effort.as_deref(), Some("high"));
    assert!(over.back_exact);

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

/// A session relaunched by rung 1 that takes a turn ends its card with the reason and is told once; its next undeclared
/// stop reopens the card on the next rung, as the open card would have climbed.
#[tokio::test]
async fn a_relaunched_session_that_takes_a_turn_ends_its_card_and_a_new_stop_climbs_on() {
    let (fx, file) = gate_fx(T0 + 100.0);
    *fx.ladder.catalog.lock().unwrap() = strings(&["p/deepseek-v4-flash"]);
    fx.gate(T0 + 130.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(card.rung, 1);
    let calls = fx.ladder.log().len();

    fx.host.set_status("Ann", "working");
    fx.gate(T0 + 200.0).await;
    none(&fx.cards("a"));
    let ended = fx.card("a", "undeclared-stop").unwrap();
    assert_eq!(ended.id, card.id);
    assert_eq!(
        (ended.cleared_by.as_deref(), ended.outcome.as_deref()),
        (Some("overlord"), Some("recovered: Ann is working again"))
    );
    let log = fx.ladder.log();
    assert_eq!(log.len(), calls + 1, "{log:?}");
    assert!(
        log[calls].starts_with(&format!(
            "tell Ann a: B{} (Ann stopped without declaring what it waits on) ended: Ann is working again.",
            card.id
        )),
        "{}",
        log[calls]
    );
    // Told once, however many rounds see it working.
    fx.gate(T0 + 260.0).await;
    assert_eq!(fx.ladder.log().len(), calls + 1);

    // The restart looped into another undeclared stop: a new card, on rung 2.
    fx.host.set_status("Ann", "idle");
    stamp(&file, T0 + 300.0);
    fx.gate(T0 + 330.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    let again = fx.card("a", "undeclared-stop").unwrap();
    assert_ne!(again.id, card.id);
    assert_eq!(again.rung, 2);
    assert!(
        fx.ladder
            .log()
            .contains(&"move Ann p/deepseek-v4-flash".to_owned())
    );
}

/// A relaunched session that never takes a turn keeps its card: a process that exists is no recovery.
#[tokio::test]
async fn a_relaunched_session_that_never_takes_a_turn_keeps_its_card() {
    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.gate(T0 + 130.0).await;
    let calls = fx.ladder.log().len();
    fx.gate(T0 + 400.0).await;
    fx.gate(T0 + 900.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    assert_eq!(fx.card("a", "undeclared-stop").unwrap().outcome, None);
    assert_eq!(fx.ladder.log().len(), calls);
}

/// A declared stop between a recovery and the next undeclared stop starts the ladder over on rung 1.
#[tokio::test]
async fn a_declared_stop_after_a_recovery_starts_the_ladder_over() {
    let (fx, file) = gate_fx(T0 + 100.0);
    fx.gate(T0 + 130.0).await;
    fx.host.set_status("Ann", "working");
    fx.gate(T0 + 200.0).await;
    none(&fx.cards("a"));

    fx.host.set_status("Ann", "idle");
    stamp(&file, T0 + 250.0);
    fx.declare_wait("a");
    fx.gate(T0 + 300.0).await;
    let wait = blockers::open_of(&fx.db(), KEY, "a").unwrap();
    assert_eq!(wait.len(), 1);
    blockers::clear(&fx.db(), KEY, wait[0].id, "Ann", "cleared", T0 + 310.0).unwrap();

    stamp(&file, T0 + 400.0);
    fx.gate(T0 + 430.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    assert_eq!(fx.card("a", "undeclared-stop").unwrap().rung, 1);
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

#[tokio::test]
async fn rung_two_does_not_move_to_itself_or_move_without_a_return_pair() {
    let rescue = "p/deepseek-v4-flash";
    for (live, reason) in [
        (
            Some(rescue),
            "the only matching rescue model is already running",
        ),
        (None, "no model to return to"),
    ] {
        let (fx, file) = gate_fx(T0 + 100.0);
        crate::store::sessions::set_model(&fx.db(), KEY, "Ann", Some("old-bare-selector")).unwrap();
        {
            let mut models = fx.host.models.lock().unwrap();
            models.remove("Ann");
            if let Some(model) = live {
                models.insert(
                    "Ann".to_owned(),
                    SessionModel {
                        model: model.to_owned(),
                        thinking: None,
                    },
                );
            }
        }
        *fx.ladder.catalog.lock().unwrap() = strings(&[rescue]);
        fx.gate(T0 + 130.0).await;
        stamp(&file, T0 + 200.0);
        fx.gate(T0 + 230.0).await;
        let card = fx.card("a", "undeclared-stop").unwrap();
        assert_eq!(card.rung, 3);
        assert!(card.detail.as_deref().unwrap().contains(reason));
        assert!(!fx.ladder.log().iter().any(|l| l.starts_with("move ")));
        assert!(
            crate::store::overrides::override_of(&fx.db(), KEY, "Ann")
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn a_second_temporary_move_keeps_the_original_rollback() {
    use crate::store::overrides::{ModelOverride, override_of, put_override};

    const RESCUE: &str = "p/deepseek-v4-flash";
    for error in [
        None,
        Some(Error::refused("rescue model refused")),
        Some(Error::Unanswered("lost switch reply".to_owned())),
    ] {
        let (fx, file) = gate_fx(T0 + 100.0);
        *fx.ladder.catalog.lock().unwrap() = strings(&[RESCUE]);
        fx.gate(T0 + 130.0).await;
        let previous = ModelOverride {
            session: "Ann".to_owned(),
            slug: Some("a".to_owned()),
            configured: None,
            back: "p/original".to_owned(),
            back_effort: Some("high".to_owned()),
            back_exact: true,
            model: "p/worker".to_owned(),
            reason: "provider fallback".to_owned(),
            since: T0 + 135.0,
        };
        put_override(&fx.db(), KEY, &previous).unwrap();
        *fx.ladder.move_error.lock().unwrap() = error.clone();

        stamp(&file, T0 + 200.0);
        fx.gate(T0 + 230.0).await;
        let card = fx.card("a", "undeclared-stop").unwrap();
        let current = override_of(&fx.db(), KEY, "Ann").unwrap().unwrap();
        assert_eq!(current.back, "p/original", "{error:?}");
        assert_eq!(current.back_effort.as_deref(), Some("high"), "{error:?}");
        assert!(current.back_exact, "{error:?}");
        match error {
            None => {
                assert_eq!(card.rung, 2);
                assert_eq!(current.model, RESCUE);
                assert!(!current.unconfirmed());
            }
            Some(Error::Refused { .. }) => {
                assert_eq!(card.rung, 3);
                assert_eq!(current, previous);
            }
            Some(Error::Unanswered(_)) => {
                assert_eq!(card.rung, 3);
                assert_eq!(current.model, RESCUE);
                assert!(current.unconfirmed());
                assert!(card.detail.unwrap().contains("rollback is still recorded"));
            }
            other => panic!("unexpected case: {other:?}"),
        }
    }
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

#[tokio::test]
async fn a_pending_main_handoff_covers_later_stops_after_clear_until_withdrawn() {
    use crate::lenses::questions::{Question, QuestionKind};
    use crate::store::asks::{
        AskState, HandoffWake, claim_user_answer, finish_handoff_dispatch, handoff_answer_sent,
        raise_handoff_question, raise_question, withdraw_question,
    };

    let (fx, file) = gate_fx(T0 + 100.0);
    let question = Question {
        id: "external-result".to_owned(),
        title: "Did the synthetic check pass?".to_owned(),
        context: Vec::new(),
        recommendation: None,
        kind: QuestionKind::Done {
            command: "Report the synthetic result".to_owned(),
        },
    };
    let id = raise_question(&fx.db(), KEY, "Lead", &question, None, T0).unwrap();
    fx.gate(T0 + 130.0).await;
    let card = fx.card("a", "undeclared-stop").unwrap();
    blockers::clear(&fx.db(), KEY, card.id, "Lead", "cleared", T0 + 140.0).unwrap();

    let linked =
        raise_handoff_question(&fx.db(), KEY, "Lead", &question, None, "a", T0 + 145.0).unwrap();
    assert_ne!(
        linked, id,
        "linking changes the question's authorization scope"
    );
    fx.gate(T0 + 170.0).await;
    none(&fx.cards("a"));

    assert!(withdraw_question(&fx.db(), "Lead", &question.id, T0 + 175.0).unwrap());
    fx.gate(T0 + 180.0).await;
    let abandoned = fx.card("a", "undeclared-stop").unwrap();
    assert_ne!(
        abandoned.id, card.id,
        "withdrawn after Clear with no new worker turn"
    );
    assert_eq!(abandoned.rung, 1);
    blockers::clear(&fx.db(), KEY, abandoned.id, "Lead", "cleared", T0 + 190.0).unwrap();

    let next =
        raise_handoff_question(&fx.db(), KEY, "Lead", &question, None, "a", T0 + 195.0).unwrap();
    stamp(&file, T0 + 200.0);
    fx.gate(T0 + 230.0).await;
    none(&fx.cards("a"));
    assert_eq!(fx.ladder.log().len(), 6);
    let ask = crate::store::asks::ask_of(&fx.db(), next).unwrap().unwrap();
    assert_eq!(
        claim_user_answer(
            &fx.db(),
            &ask,
            AskState::Cancelled,
            None,
            "user",
            T0 + 240.0
        )
        .unwrap(),
        Some(true)
    );
    fx.gate(T0 + 280.0).await;
    none(&fx.cards("a")); // The claim is not the end of delivery.
    assert!(handoff_answer_sent(&fx.db(), next, T0 + 290.0).unwrap());
    fx.gate(T0 + 340.0).await;
    none(&fx.cards("a")); // A slow worker wake is still in flight.
    finish_handoff_dispatch(&fx.db(), next, HandoffWake::Accepted, T0 + 350.0).unwrap();
    let mut later = question;
    later.id = "second-result".to_owned();
    raise_handoff_question(&fx.db(), KEY, "Lead", &later, None, "a", T0 + 351.0).unwrap();
    assert!(withdraw_question(&fx.db(), "Lead", &later.id, T0 + 352.0).unwrap());
    fx.gate(T0 + 353.0).await;
    assert!(
        fx.cards("a").is_empty(),
        "a later withdrawal cannot erase answer wake grace"
    );
    fx.gate(T0 + 380.0).await;
    assert_eq!(
        fx.cards("a"),
        ["broken-agent/undeclared-stop"],
        "a wake that never led to a turn does not hold the ticket"
    );
}

#[tokio::test]
async fn wake_failure_during_gate_status_await_is_not_an_undeclared_stop() {
    use crate::lenses::questions::{Question, QuestionKind};
    use crate::store::asks::{
        AskState, HandoffWake, ask_of, claim_user_answer, finish_handoff_dispatch,
        handoff_answer_sent, raise_handoff_question,
    };

    let (fx, _) = gate_fx(T0 + 100.0);
    fx.reconcile(T0 + 150.0).await;
    let q = Question {
        id: "result".to_owned(),
        title: "Did the synthetic check pass?".to_owned(),
        context: Vec::new(),
        recommendation: None,
        kind: QuestionKind::Done {
            command: "Report the result".to_owned(),
        },
    };
    let id = raise_handoff_question(&fx.db(), KEY, "Lead", &q, None, "a", T0 + 151.0).unwrap();
    let ask = ask_of(&fx.db(), id).unwrap().unwrap();
    claim_user_answer(
        &fx.db(),
        &ask,
        AskState::Cancelled,
        None,
        "user",
        T0 + 152.0,
    )
    .unwrap();
    assert!(handoff_answer_sent(&fx.db(), id, T0 + 153.0).unwrap());

    let (entered, waiting) = oneshot::channel();
    let (release, resume) = oneshot::channel();
    *fx.host.pause_status.lock().unwrap() = Some(StatusPause { entered, resume });
    tokio::join!(gate_all(&fx.swarm, &fx.ladder, T0 + 160.0), async {
        waiting.await.unwrap();
        assert!(
            fx.cards("a").is_empty(),
            "the workspace's failure sync has already run"
        );
        finish_handoff_dispatch(&fx.db(), id, HandoffWake::Unconfirmed, T0 + 159.0).unwrap();
        release.send(()).unwrap();
    });
    assert!(
        !fx.cards("a")
            .iter()
            .any(|card| card.ends_with("/undeclared-stop"))
    );
    assert!(
        fx.ladder.log().is_empty(),
        "the gate did not try to repair an agent that declared its wait"
    );
    fx.gate(T0 + 170.0).await;
    assert_eq!(fx.cards("a"), ["broken-infra/handoff-wake-unconfirmed"]);
}

#[tokio::test]
async fn an_unconfirmed_handoff_wake_is_infrastructure_failure_not_an_undeclared_stop() {
    use crate::lenses::questions::{Question, QuestionKind};
    use crate::store::asks::{
        AskState, HandoffWake, ask_of, claim_user_answer, finish_handoff_dispatch,
        handoff_answer_sent, pending_handoff, raise_handoff_question, withdraw_question,
    };

    let (fx, file) = gate_fx(T0 + 100.0);
    let q = Question {
        id: "result".to_owned(),
        title: "Did the synthetic check pass?".to_owned(),
        context: Vec::new(),
        recommendation: None,
        kind: QuestionKind::Done {
            command: "Report the result".to_owned(),
        },
    };
    let fail = |at| {
        let db = fx.db();
        let id = raise_handoff_question(&db, KEY, "Lead", &q, None, "a", at).unwrap();
        let ask = ask_of(&db, id).unwrap().unwrap();
        claim_user_answer(&db, &ask, AskState::Cancelled, None, "user", at + 1.0).unwrap();
        assert!(handoff_answer_sent(&db, id, at + 2.0).unwrap());
        finish_handoff_dispatch(&db, id, HandoffWake::Unconfirmed, at + 3.0).unwrap();
        assert!(!pending_handoff(&db, KEY, "a").unwrap());
        id
    };
    fail(T0 + 129.0);

    // An already-running unrelated turn wrote after delivery failed.
    stamp(&file, T0 + 134.0);
    fx.gate(T0 + 160.0).await;
    assert_eq!(fx.cards("a"), ["broken-infra/handoff-wake-unconfirmed"]);
    let infra = fx.card("a", "handoff-wake-unconfirmed").unwrap();
    fx.session("Bob");
    tickets::assign(&fx.db(), KEY, "a", "Bob", T0 + 161.0).unwrap();
    tickets::assign(&fx.db(), KEY, "a", "Ann", T0 + 162.0).unwrap();
    let successor_wake = fail(T0 + 163.0);
    blockers::clear(
        &fx.db(),
        KEY,
        infra.id,
        "Lead",
        "followed up the old failure",
        T0 + 170.0,
    )
    .unwrap();
    fx.gate(T0 + 172.0).await;
    assert_eq!(fx.cards("a"), ["broken-infra/handoff-wake-unconfirmed"]);
    let successor = fx.card("a", "handoff-wake-unconfirmed").unwrap();
    assert_eq!(
        successor.target.as_deref(),
        Some(successor_wake.to_string().as_str())
    );
    assert_ne!(successor.id, infra.id);
    blockers::clear(
        &fx.db(),
        KEY,
        successor.id,
        "Lead",
        "followed up the new failure",
        T0 + 175.0,
    )
    .unwrap();
    fx.gate(T0 + 180.0).await;
    none(&fx.cards("a"));
    stamp(&file, T0 + 200.0);
    fx.gate(T0 + 230.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);

    fail(T0 + 240.0);
    fx.gate(T0 + 245.0).await;
    assert_eq!(fx.cards("a"), ["broken-infra/handoff-wake-unconfirmed"]);
    raise_handoff_question(&fx.db(), KEY, "Lead", &q, None, "a", T0 + 246.0).unwrap();
    assert!(withdraw_question(&fx.db(), "Lead", &q.id, T0 + 247.0).unwrap());
    fx.gate(T0 + 250.0).await;
    assert_eq!(
        fx.cards("a"),
        [
            "broken-infra/handoff-wake-unconfirmed",
            "broken-agent/undeclared-stop",
        ],
        "a distinct abandoned handoff still alerts even while the old delivery failure remains visible"
    );
}

#[tokio::test]
async fn clearing_a_main_managed_handoff_waits_for_a_real_wake_but_not_for_a_quiet_clear() {
    use crate::idleness::records::{Clearer, LinkClear, LinkDispatch, clear_managed_watch};
    use crate::idleness::wake;

    for notifying in [false, true] {
        let (fx, _file) = gate_fx(T0 + 100.0);
        fx.gate(T0 + 130.0).await;
        let original = fx.card("a", "undeclared-stop").unwrap();
        blockers::clear(&fx.db(), KEY, original.id, "Lead", "cleared", T0 + 135.0).unwrap();
        let (watch, _) = blockers::raise(
            &fx.db(),
            KEY,
            &NewBlocker {
                slug: "a",
                kind: BlockerKind::Parked,
                name: "probe:synthetic-result-reported",
                target: None,
                prose: "Wait for the synthetic result",
                detail: None,
                raised_by: "Lead",
                owner: Some("Lead"),
                next_ts: Some(T0 + 140.0),
                every_s: Some(300.0),
            },
            T0 + 140.0,
        )
        .unwrap();
        fx.gate(T0 + 170.0).await;
        assert_eq!(fx.cards("a"), ["parked/probe:synthetic-result-reported"]);

        if notifying {
            fx.at(T0 + 175.0);
            let claim = {
                let db = fx.db();
                let row = blockers::get(&db, KEY, watch).unwrap().unwrap();
                clear_managed_watch(
                    &db,
                    KEY,
                    &row,
                    Clearer::Session("Lead"),
                    LinkClear {
                        by: "Lead",
                        from: "Lead",
                        outcome: Some("cleared"),
                        reason: Some("stale"),
                        delivery: LinkDispatch::Cli(Some(&fx.clock)),
                        now: T0 + 175.0,
                    },
                )
                .unwrap()
                .unwrap()
                .delivery
                .claim
                .unwrap()
            };
            let (later, _) = blockers::raise(
                &fx.db(),
                KEY,
                &NewBlocker {
                    slug: "a",
                    kind: BlockerKind::Parked,
                    name: "probe:other-result-reported",
                    target: None,
                    prose: "Wait for another synthetic result",
                    detail: None,
                    raised_by: "Lead",
                    owner: Some("Lead"),
                    next_ts: Some(T0 + 180.0),
                    every_s: Some(300.0),
                },
                T0 + 180.0,
            )
            .unwrap();
            blockers::clear(&fx.db(), KEY, later, "user", "cleared", T0 + 185.0).unwrap();
            init_workspace(
                &fx.db(),
                KEY,
                "Next",
                T0 + 190.0,
                &WorkspaceFields::default(),
            )
            .unwrap();
            // Neither a later quiet clear nor Main's rename erases this in-flight wake.
            fx.gate(T0 + 235.0).await;
            none(&fx.cards("a"));
            assert_eq!(
                wake::deliver(&fx.swarm.db, &fx.clock, fx.told.as_ref(), claim)
                    .await
                    .unwrap()
                    .as_deref(),
                Some("Ann")
            );
            fx.gate(T0 + 236.0).await;
            none(&fx.cards("a"));
            fx.gate(T0 + 270.0).await;
        } else {
            blockers::clear(&fx.db(), KEY, watch, "user", "cleared", T0 + 175.0).unwrap();
            fx.gate(T0 + 180.0).await;
        }
        assert_ne!(fx.card("a", "undeclared-stop").unwrap().id, original.id);
    }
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

/// A ready or called slot waits on its call and overlord's land, others' work: its idle session opens no card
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
    let mut pass = ReconcilePass::default();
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
    let mut pass = ReconcilePass::default();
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
    let guidance = &alerts[0].why;
    assert!(guidance.contains(why), "{guidance}");
    assert!(
        guidance.contains("Settings → Roles") && guidance.contains("Model tab"),
        "{guidance}"
    );
    assert!(guidance.contains("overlord main restart"), "{guidance}");
    assert!(guidance.contains("resume this conversation"), "{guidance}");
    assert!(!guidance.contains("overlord restart --model"), "{guidance}");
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
    let name = "Orca";
    fx.host.child(name);
    fx.host.set_status(name, "working");
    fx.db()
        .tx(|conn| {
            record_standing(
                conn,
                KEY,
                Profile::Orchestrator,
                &NewSession {
                    name,
                    profile: Some(Profile::Orchestrator),
                    pane: Some(name),
                    home: Some(name),
                    ..NewSession::default()
                },
                T0,
            )
        })
        .unwrap();
    fx.reconcile(T0 + 100.0).await;
    let (joined, active): (Option<f64>, Option<f64>) = fx
        .db()
        .conn()
        .query_row(
            "SELECT joined_ts, last_activity_ts FROM sessions WHERE workspace=? AND name=?",
            [KEY, name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((joined, active), (Some(T0), Some(T0 + 100.0)));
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
    fx.host.set_status("Ann", "working");
    assert_eq!(
        fx.reconcile(T0 + 300.0).await.cleared,
        strings(&["a:lost-wake"])
    );
}

fn queue_check_wake(fx: &Fx, slug: &str) -> i64 {
    use crate::idleness::records::{WaitSettlement, settle_wait};
    use crate::notice::{Notice, OVERLORD};

    fx.declare_wait(slug);
    let card = fx.card(slug, "pr-checks-done").unwrap();
    let db = fx.db();
    let evaluated = blockers::wait_generation(&db, KEY, slug).unwrap().unwrap();
    let note = Notice {
        tag: slug,
        subject: "checks passed",
        from: OVERLORD,
        body: "",
    };
    assert!(matches!(
        settle_wait(
            &db,
            KEY,
            &card,
            &evaluated,
            "passed",
            &note,
            &fx.clock,
            fx.clock.now()
        )
        .unwrap(),
        WaitSettlement::Cleared
    ));
    card.id
}

#[tokio::test]
async fn a_normal_wait_receipt_still_drives_lost_wake_but_not_for_the_next_holder() {
    use crate::idleness::wake;

    let fx = Fx::new();
    fx.session("Ann");
    fx.session("Bob");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    fx.at(T0 + 100.0);
    let id = queue_check_wake(&fx, "a");
    let claim = wake::claim(&fx.db(), id, &fx.clock).unwrap().unwrap();
    assert_eq!(
        wake::deliver(&fx.swarm.db, &fx.clock, fx.swarm.notify.as_ref(), claim)
            .await
            .unwrap()
            .as_deref(),
        Some("Ann")
    );

    assert_eq!(
        fx.reconcile(T0 + 280.0).await.opened,
        strings(&["a:lost-wake"])
    );
    crate::store::tickets::assign(&fx.db(), KEY, "a", "Bob", T0 + 300.0).unwrap();
    assert_eq!(
        fx.reconcile(T0 + 301.0).await.cleared,
        strings(&["a:lost-wake"])
    );
}

#[tokio::test]
async fn the_gate_defers_a_queued_tickets_ordinary_wait_wake_while_it_can_still_deliver() {
    use crate::idleness::wake;

    let (fx, _file) = gate_fx(T0 + 100.0);
    fx.ticket("queued", "Ann", T0 + 1.0, None);
    fx.at(T0 + 120.0);
    let id = queue_check_wake(&fx, "queued");
    fx.gate(T0 + 130.0).await;
    none(&fx.cards("a"));
    none(&fx.ladder.log());

    let claim = wake::claim(&fx.db(), id, &fx.clock).unwrap();
    assert!(claim.is_some());
    fx.gate(T0 + 140.0).await;
    none(&fx.ladder.log());

    // A process lost after claiming may have sent; it cannot stop the gate indefinitely or retry the wake.
    fx.gate(T0 + 430.0).await;
    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
    assert_eq!(fx.ladder.log().len(), 3);
}

#[derive(Debug, Default)]
struct HeldOrdinaryNotice {
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    lose_receipt: bool,
}

impl crate::notice::Notify for HeldOrdinaryNotice {
    fn notify<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.entered.notify_one();
            self.release.notified().await;
            if self.lose_receipt {
                Err(Error::Unanswered(
                    "synthetic transport lost its receipt".into(),
                ))
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn admitted_ordinary_delivery_fences_the_original_watchdog_sample_after_source_close_or_move()
{
    use crate::idleness::wake;
    for close in [true, false] {
        for lose_receipt in [false, true] {
            let (fx, _file) = gate_fx(T0 + 100.0);
            fx.session("Bob");
            fx.ticket("queued", "Ann", T0 + 1.0, None);
            fx.reconcile(T0 + 130.0).await;
            let id = queue_check_wake(&fx, "queued");
            let claim = wake::claim(&fx.db(), id, &fx.clock).unwrap().unwrap();
            let transport = HeldOrdinaryNotice {
                lose_receipt,
                ..HeldOrdinaryNotice::default()
            };
            let receipt_persisted = tokio::sync::Notify::new();
            let (accepted, ()) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(
                    async {
                        let result =
                            wake::deliver(&fx.swarm.db, &fx.clock, &transport, claim).await;
                        receipt_persisted.notify_one();
                        result
                    },
                    async {
                        transport.entered.notified().await;
                        if close {
                            tickets::close(
                                &fx.db(),
                                KEY,
                                "queued",
                                "Lead",
                                "closed by Lead",
                                fx.clock.now(),
                            )
                            .unwrap();
                        } else {
                            tickets::assign(&fx.db(), KEY, "queued", "Bob", fx.clock.now())
                                .unwrap();
                        }
                        // Reconcile missed the pane; this separate gate read still sees Ann idle.
                        crate::store::sessions::record_pane_read(
                            &fx.db(),
                            KEY,
                            "Ann",
                            true,
                            fx.clock.now(),
                        )
                        .unwrap();
                        gate_all(&fx.swarm, &fx.ladder, fx.clock.now()).await;
                        none(&fx.ladder.log());

                        let (entered, waiting) = oneshot::channel();
                        let (release, resume) = oneshot::channel();
                        *fx.host.pause_status.lock().unwrap() =
                            Some(StatusPause { entered, resume });
                        tokio::join!(gate_all(&fx.swarm, &fx.ladder, fx.clock.now()), async {
                            waiting.await.unwrap();
                            fx.at(T0 + 131.0);
                            transport.release.notify_one();
                            receipt_persisted.notified().await;
                            release.send(()).unwrap();
                        });
                        none(&fx.ladder.log());
                    }
                )
            })
            .await
            .unwrap();
            assert_eq!(
                accepted.unwrap().as_deref(),
                (!lose_receipt).then_some("Ann")
            );
            if !close {
                assert_eq!(
                    blockers::get(&fx.db(), KEY, id).unwrap().unwrap().woken_ts,
                    None
                );
            }
            blockers::sync_wait_wake_failures(&fx.db(), KEY, fx.clock.now()).unwrap();
            none(&fx.cards("queued"));
            fx.gate(T0 + 132.0).await;
            assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
            assert_eq!(fx.ladder.log().len(), 3);
        }
    }
}

#[tokio::test]
async fn an_admitted_wake_does_not_fence_a_replacement_route_or_survive_its_cutoff() {
    use crate::idleness::wake;

    for replace in [true, false] {
        let (fx, _file) = gate_fx(T0 + 100.0);
        fx.ticket("queued", "Ann", T0 + 1.0, None);
        fx.reconcile(T0 + 130.0).await;
        let id = queue_check_wake(&fx, "queued");
        let claim = wake::claim(&fx.db(), id, &fx.clock).unwrap().unwrap();
        let transport = HeldOrdinaryNotice::default();
        let (receipt, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                wake::deliver(&fx.swarm.db, &fx.clock, &transport, claim),
                async {
                    transport.entered.notified().await;
                    if replace {
                        fx.sql(&format!(
                            "UPDATE sessions SET retired_ts={T0} WHERE workspace='{KEY}' AND name='Ann';
                             UPDATE sessions SET retired_ts=NULL WHERE workspace='{KEY}' AND name='Ann';"
                        ));
                        fx.at(T0 + 131.0);
                    } else {
                        fx.at(T0 + 430.0);
                        // Terminalization at the cutoff must not turn a lost claim into a fresh observation fence.
                        wake::DispatchPool::default().tick_and_join(&fx.swarm).await;
                    }
                    gate_all(&fx.swarm, &fx.ladder, fx.clock.now()).await;
                    assert_eq!(fx.cards("a"), ["broken-agent/undeclared-stop"]);
                    assert_eq!(fx.ladder.log().len(), 3);
                    transport.release.notify_one();
                }
            )
        })
        .await
        .unwrap();
        assert_eq!(receipt.unwrap().as_deref(), replace.then_some("Ann"));
    }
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
// pull requests

const PR: &str = "https://github.com/o/r/pull/7";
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

/// The incident of 2026-12-11 to 20: "no backup target" was told and fixed, then "ssh … Connection timed out" failed
/// every hour for nine days under the same run of failures, and nobody was told. A new cause is told at once, the same
/// cause again each day it lasts, and an error differing only in its numbers is the same cause.
#[tokio::test]
async fn a_failing_backup_is_told_again_for_a_new_cause_and_each_day_it_lasts() {
    let fx = alert_fx();
    fx.sql(&format!(
        "INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts)
         VALUES ('{KEY}', 'backup', '7 * * * *', 'backup.run', {T0}, {T0})"
    ));
    let failed = |at: f64, error: &str| {
        fx.db()
            .conn()
            .execute(
                "INSERT INTO backups (started_ts, ended_ts, ok, error) VALUES (?, ?, 0, ?)",
                rusqlite::params![at, at + 5.0, error],
            )
            .unwrap();
    };
    let no_target = "Error: no backup target: set backup.target";
    // Each run's scratch dir has a random name; only the reason at the end of the line is the cause.
    let timed_out = |seconds: u32| {
        let scratch = char::from(b'a' + u8::try_from(seconds % 26).unwrap());
        format!(
            "BackupError: rsync exited 255: ssh: connect to host nas from /tmp/overlord-backup-K{scratch}Q: Connection timed out after {seconds}s\r\nrsync: connection unexpectedly closed"
        )
    };
    for at in [T0, T0 + 3600.0, T0 + 7200.0] {
        failed(at, no_target);
    }
    alert(&fx, T0 + 7300.0).await;
    assert_eq!(fx.told.heads("[alert]").len(), 1);
    assert!(body(&fx.told.sent()[0]).contains("no backup target"));

    // The target is set; the NAS cannot be reached. Same run of failures, new cause: told on its first failure.
    failed(T0 + 10_800.0, &timed_out(131));
    alert(&fx, T0 + 10_900.0).await;
    assert_eq!(fx.told.heads("[alert]").len(), 2);
    let sent = fx.told.sent();
    let text = body(&sent[1]);
    assert!(text.contains("4 runs in a row"), "{text}");
    assert!(text.contains("Connection timed out"), "{text}");

    // The same cause hour after hour, its numbers aside: not told again within the day.
    for hour in 1..=23 {
        let at = T0 + 10_800.0 + f64::from(hour) * 3600.0;
        failed(at, &timed_out(120 + hour));
        alert(&fx, at + 100.0).await;
    }
    assert_eq!(fx.told.heads("[alert]").len(), 2);

    // A day after the cause began, still failing: told again.
    let next_day = T0 + 10_800.0 + 86_400.0;
    failed(next_day, &timed_out(196));
    alert(&fx, next_day + 100.0).await;
    assert_eq!(fx.told.heads("[alert]").len(), 3);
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

/// The GraphQL calls the passes made: none, every pull request read is REST's (`merge::gh_rest`).
fn graphql_calls(fx: &Fx) -> Vec<String> {
    fx.exec.calls("gh api graphql")
}

/// The REST reads the passes made whose path contains `contains`.
fn rest_reads(fx: &Fx, contains: &str) -> Vec<String> {
    fx.exec
        .calls("gh api --include")
        .into_iter()
        .filter(|c| c.contains(contains))
        .collect()
}

#[tokio::test]
async fn a_tickets_pull_request_is_read_by_its_branch_at_most_once_per_ttl() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    prs(&fx, &mut memory, T0).await;
    assert_eq!(recorded(&fx, "s"), (Some(7), Some(PR.to_owned())));
    none(&graphql_calls(&fx));
    let branch = "repos/o/r/pulls?head=o:feat/s&state=all";
    assert_eq!(rest_reads(&fx, branch).len(), 1, "its branch");
    assert_eq!(
        rest_reads(&fx, "repos/o/r/pulls?state=open").len(),
        1,
        "its set"
    );
    prs(&fx, &mut memory, T0 + 10.0).await;
    assert_eq!(rest_reads(&fx, branch).len(), 1);
    prs(&fx, &mut memory, T0 + PR_TTL_SECONDS + 1.0).await;
    assert_eq!(rest_reads(&fx, branch).len(), 2);
}

#[tokio::test]
async fn the_tickets_of_one_repository_are_read_in_one_github_call() {
    let fx = pr_fx();
    let mut memory = PrMemory::new();
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.ticket("u", "Ann", T0, Some("/wt/u"));
    fx.exec.on("-C /wt/u rev-parse", Ran::ok("feat/u\n"));
    prs(&fx, &mut memory, T0).await;
    none(&graphql_calls(&fx));
    assert_eq!(rest_reads(&fx, "head=o:feat/s&state=all").len(), 1);
    assert_eq!(rest_reads(&fx, "head=o:feat/u&state=all").len(), 1);
    assert_eq!(
        rest_reads(&fx, "repos/o/r/pulls?state=open").len(),
        1,
        "the repository's open list is read once for both tickets"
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

#[tokio::test]
async fn an_attached_ci_wait_follows_its_pr_when_the_repository_name_is_reused() {
    use crate::store::blockers::{self, BlockerKind, NewBlocker};

    let fx = pr_fx();
    stranded_slot(&fx);
    fx.sql("UPDATE merge_slot SET state='cancelled' WHERE slot_no=6");
    let (id, _) = blockers::raise(
        &fx.db(),
        KEY,
        &NewBlocker {
            slug: "old",
            kind: BlockerKind::Wait,
            name: "pr-checks-done",
            target: Some("https://github.com/o/r/pull/7"),
            prose: "checks run on the attached head",
            detail: Some("5:h"),
            owner: None,
            raised_by: "overlord",
            next_ts: None,
            every_s: None,
        },
        T0,
    )
    .unwrap();

    adopt_o_r(&fx).await.unwrap();
    let moved = blockers::get(&fx.db(), KEY, id).unwrap().unwrap();
    assert_eq!(
        moved.target.as_deref(),
        Some("https://github.com/o/r-old/pull/7")
    );
    assert!(moved.cleared_ts.is_none());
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
    none(&graphql_calls(&fx));
    assert!(
        !rest_reads(&fx, "repos/o/r/pulls/7").is_empty(),
        "read by its number"
    );
    none(&rest_reads(&fx, "pulls?head="));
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
    none(&graphql_calls(&fx));
    assert_eq!(
        rest_reads(&fx, "repos/o/r/pulls?head=o:feat/s&state=all").len(),
        1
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
        .on("--include repos/o/r", Ran::code(1).with_err("HTTP 502"));
    prs(&fx, &mut memory, T0).await;
    assert_eq!(
        rest_reads(&fx, "repos/o/r").len(),
        1,
        "the first failed read ends o/r's read for its three tickets"
    );
    assert_eq!(recorded(&fx, "f1"), (None, None));
    assert_eq!(
        recorded(&fx, "z"),
        (Some(7), Some("https://github.com/o/z/pull/7".to_owned()))
    );
    prs(&fx, &mut memory, T0 + 60.0).await;
    assert_eq!(
        rest_reads(&fx, "repos/o/r").len(),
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    // `subjects.auto-close` off (the default): the notice woke its session, and overlord's self-close leaves the
    // merged ticket open for that session to close.
    let closed = crate::swarm::self_close::close_pass(&fx.swarm, KEY, T0 + 3600.0)
        .await
        .unwrap();
    assert!(closed.is_empty(), "{closed:?}");
    let ticket = crate::store::tickets::get(&fx.swarm.db(), KEY, "fix").unwrap();
    assert!(ticket.closed.is_none(), "{ticket:?}");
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
async fn the_merge_commits_push_pipeline_is_recorded_as_the_links_main_ci() {
    let fx = Fx::new();
    orchestrator(&fx);
    merged_with_red_push(&fx);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    let links = crate::swarm::links::task_links(&fx.db(), KEY, &["fix".to_owned()]).unwrap();
    let link = &links["fix"].links[0];
    assert_eq!(link.trunk.len(), 1, "{:?}", link.trunk);
    let main = &link.trunk[0];
    assert_eq!(
        (main.kind, main.sha.as_str()),
        (crate::store::task_link_checks::TrunkCiKind::Main, HEAD_B)
    );
    let runs: Vec<(&str, crate::swarm::links::RunState)> = main
        .checks
        .runs
        .iter()
        .map(|r| (r.name.as_str(), r.state))
        .collect();
    assert_eq!(
        runs,
        [
            ("main / rust", crate::swarm::links::RunState::Failed),
            ("main / web", crate::swarm::links::RunState::Passed),
        ]
    );
    assert_eq!(link.checks.runs.len(), 0, "the head's checks stay its own");
}

#[tokio::test]
async fn a_link_merged_more_than_a_day_ago_is_not_watched_though_it_was_read_since() {
    let fx = Fx::new();
    orchestrator(&fx);
    merged_with_red_push_at(&fx, T0 - crate::merge::post_merge::WINDOW_SECONDS - 1.0);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    none(&fx.exec.calls("gh api graphql"));
    none(&fx.exec.calls("gh pr view"));
    for pr in [5, 6] {
        let pull = format!("repos/{MERGE_REPO}/pulls/{pr}");
        let reads = fx.exec.calls("gh api --include");
        assert_eq!(
            reads.iter().filter(|c| c.ends_with(&pull)).count(),
            1,
            "#{pr} is read once in the round: {reads:?}"
        );
    }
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    let sent = fx.told.sent();
    assert_eq!(
        sent.len(),
        1,
        "only the green notice, no check-red: {sent:?}"
    );
    assert!(
        body(&sent[0]).contains("is ready to call: green on aaaaaaa"),
        "{sent:?}"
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    assert_eq!(fx.told.sent(), Vec::new(), "no check-red notice");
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, "ci-red").unwrap(), 0);
    assert_eq!(
        count_events(&fx.db(), KEY, 1, crate::merge::ci_red::TOLD).unwrap(),
        0,
        "a check the override covers wakes nobody"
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
        async {
            SlotsPass::compatibility_fixture(fx.exec())
                .run(&fx.swarm)
                .await
                .unwrap();
        }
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
            "[fix] merge slot: #1 alice-dev/minutier#5",
            "[fix] task link: alice-dev/minutier#5 check red: rust",
        ],
        "its holder hears each (head, check) once too"
    );
}

#[tokio::test]
async fn a_push_to_a_ready_slot_wakes_its_owner_and_still_notifies_the_orchestrator() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        open_with_checks(HEAD_B, &[("pr / rust", "SUCCESS")]),
    );
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    pass.run(&fx.swarm).await.unwrap();

    let slot = merge_slot_now(&fx);
    assert_eq!(
        (slot.state, slot.head_sha.as_str()),
        (SlotState::Preparing, HEAD_B)
    );
    let sent = fx.told.sent();
    for recipient in ["Ann", "Orch"] {
        let notices: Vec<_> = sent
            .iter()
            .filter(|notice| notice.0 == recipient && body(notice).contains("head moved"))
            .collect();
        assert_eq!(notices.len(), 1, "{sent:?}");
        let text = body(notices[0]);
        assert!(text.contains("from aaaaaaa to bbbbbbb"), "{text}");
        assert!(text.contains("`merge_review`"), "{text}");
    }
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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
    let mut pass = SlotsPass::compatibility_fixture(fx.exec());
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

/// The called train slot's land reads, answered so it waits for checks to start on its head: its base requires no
/// check and the head is not behind. Scripted after a test's own `compare/` answers, which would shadow them.
fn train_land_waits(fx: &Fx) {
    fx.exec.on("rules/branches/main", Ran::ok(""));
    fx.exec
        .on(&format!("repos/{MERGE_REPO}/branches/main"), Ran::ok(""));
    fx.exec.on("--jq .behind_by", Ran::ok("0"));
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Preparing);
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
    train_land_waits(&fx);
    patches_differ(&fx);
    on_pr(&fx, 30, "OPEN", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_C, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    let sent = fx.told.sent();
    let to = |who: &str| sent.iter().filter(|(t, _)| t == who).count();
    assert_eq!((to("Ann"), to("Orch")), (1, 1), "{sent:?}");
    assert!(
        sent.iter().any(|(t, text)| t == "Ann"
            && text.contains("`merge_train_drop`")
            && text.contains("ccccccc")),
        "{sent:?}"
    );
    // The train merges without #5's new commits: #5 stays open and needs review; #6 is closed with the train.
    on_pr(&fx, 30, "MERGED", HEAD_A, Some("m30"));
    fx.exec.on("gh pr close", Ran::ok(""));
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    let five = slot_with_pr(&fx, 5);
    assert_eq!(
        (five.state, five.head_sha.as_str()),
        (SlotState::Preparing, HEAD_C)
    );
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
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
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Merged, "#{pr}");
    }
    assert_eq!(fx.exec.calls("gh pr close").len(), 2);

    let fx = Fx::new();
    train_of_two(&fx, "expired");
    on_pr(&fx, 30, "CLOSED", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    for pr in [5, 6] {
        assert_eq!(slot_with_pr(&fx, pr).state, SlotState::Ready, "#{pr}");
    }
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
}

#[tokio::test]
async fn a_train_closed_unmerged_returns_its_pull_requests_to_the_queue_and_tells_their_sessions() {
    let fx = Fx::new();
    train_of_two(&fx, "ready");
    fx.sql("UPDATE merge_slot SET state='preparing' WHERE pr=6");
    on_pr(&fx, 30, "CLOSED", HEAD_A, None);
    on_pr(&fx, 5, "OPEN", HEAD_A, None);
    on_pr(&fx, 6, "OPEN", HEAD_B, None);
    SlotsPass::compatibility_fixture(fx.exec())
        .run(&fx.swarm)
        .await
        .unwrap();
    assert_eq!(slot_with_pr(&fx, 30).state, SlotState::Cancelled);
    assert_eq!(slot_with_pr(&fx, 5).state, SlotState::Ready);
    assert_eq!(slot_with_pr(&fx, 6).state, SlotState::Preparing);
    none(&crate::merge::train::active_members(&fx.db(), KEY).unwrap());
    let sent = fx.told.sent();
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Orch" && text.contains("It carried #5, #6")),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Bob" && text.contains("head in `ready`")),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|(to, text)| to == "Ann" && text.contains("head in `preparing`")),
        "{sent:?}"
    );
    none(&fx.exec.calls("gh pr close"));
}
