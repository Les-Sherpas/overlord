//! The spawn and stop of the standing orchestrator and ticket sessions, and the boot retirement of legacy scout and triager rows: the home each
//! opens, the child it starts and the rows it writes. Each case runs on `testdb()`, the fake
//! session host on the world's socket behind `RpcHost` (the production backend), and a clock frozen at `T` whose sleep returns at once, as TS's `now` and `sleep` do.
//!
//! Changed: TS injects `cron add` and `cron rm` (`world.add`, the `rm` fakes) and reads what they were asked; Rust's
//! spawn and retire call `cron::index::{add, rm}` themselves, so the cases read the `crons` rows and the `cron_changes`
//! rows each call publishes instead. `FakeSessions.refuseStart` is a host over `RpcHost` that refuses `start`. The
//! workspace's directory is a plain directory: no spawn step reads its git remote.
#![allow(clippy::assert_is_empty)]

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::caller::profile_in;
use crate::cli::tools::{Role, for_role, tools};
use crate::orchestrator::keep::spawn_standing;
use crate::profile::Profile;
use crate::rpc::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, RpcHost, SessionHost, SessionPane};
use crate::store::sessions::{Session, live_standing};
use crate::store::tokens::{TokenOwner, token_owner};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch};
use crate::swarm::models::CatalogModels;
use crate::swarm::sessions_life::{spawn_session, spawn_ticket_session};
use crate::swarm::tickets::TicketHooks;
use crate::tests::verb_support;

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};
use tokio::sync::oneshot;

mod orchestrator_keep;
mod placement_guard;
mod placement_nodes;
mod schedules;

const KEY: &str = "/test/spawn";
const T: f64 = 1_800_000_000.0;
const MODEL: &str = "openrouter/deepseek/deepseek-v4.1-flash-1017";
const MODEL_CATALOG: &str = "role-catalog.json";

/// `now` frozen at `T`; `sleep` returns at once.
#[derive(Debug)]
struct Frozen;

impl Clock for Frozen {
    fn now(&self) -> f64 {
        T
    }

    fn monotonic(&self) -> Duration {
        Duration::ZERO
    }

    fn sleep(&self, _: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(async {})
    }
}

/// `RpcHost` over the fake session host, refusing each start while `refuse_start` names why
/// (`FakeSessions.refuseStart`); a stop answers the host's error `refuse_stop` names, and stops nothing, while set.
/// Each start records in `mcp_at_start` the overlord tools `/api/mcp` lists for the launch's token at that instant:
/// omp's MCP discovery is a child's first act, and it never asks again. `linked` are uplinks the host reports beside
/// its backend's, as `node list` would see them.
#[derive(Debug)]
struct Sessions {
    inner: RpcHost,
    refuse_start: Mutex<Option<String>>,
    refuse_stop: Mutex<Option<String>>,
    next_prompt: Mutex<Option<PromptGate>>,
    next_switch: Mutex<Option<Result<SessionModel, Error>>>,
    linked: Mutex<Vec<crate::node::link::LiveNode>>,
    db: Arc<Mutex<Db>>,
    env: Env,
    mcp_at_start: Mutex<Vec<BTreeSet<String>>>,
}

#[derive(Debug)]
struct PromptGate {
    entered: oneshot::Sender<String>,
    result: oneshot::Receiver<Result<(), Error>>,
}

/// What `/api/mcp`'s `tools/list` answers `token`: the gate's `token_owner`, then the caller's role
/// (`caller::profile_in`), the custom role it runs, and its tools, Vigie off. None for a token that proves no session.
fn mcp_tools_of(db: &Db, env: &Env, token: &str) -> BTreeSet<String> {
    let Some(TokenOwner::Session { workspace, session }) = token_owner(db, token).unwrap() else {
        return BTreeSet::new();
    };
    let role = Role::of(profile_in(db, &workspace, &session).unwrap());
    let custom = crate::roles::session_role(db, &workspace, &session).unwrap();
    crate::cli::tools::for_session(tools(env).unwrap(), role, custom.as_ref(), false, false)
        .map(|t| t.name.clone())
        .collect()
}

/// Every tool `role` holds, Vigie off: what a session of that role must find at its start, no more.
fn role_tools(env: &Env, role: Role) -> BTreeSet<String> {
    for_role(tools(env).unwrap(), role, false)
        .map(|t| t.name.clone())
        .collect()
}

impl SessionHost for Sessions {
    fn open_home<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        session: &'a str,
    ) -> BoxFuture<'a, Home> {
        self.inner.open_home(cwd, label, session)
    }

    fn start<'a>(&'a self, pane: &'a str, launch: &'a Launch) -> BoxFuture<'a, ()> {
        if let Some(token) = launch.env.get("OVERLORD_TOKEN") {
            let listed = mcp_tools_of(&self.db.lock().unwrap(), &self.env, token);
            self.mcp_at_start.lock().unwrap().push(listed);
        }
        match self.refuse_start.lock().unwrap().clone() {
            Some(why) => Box::pin(async move { Err(Error::refused(why)) }),
            None => self.inner.start(pane, launch),
        }
    }

    fn stop<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        match self.refuse_stop.lock().unwrap().clone() {
            Some(why) => Box::pin(async move { Ok(Some(why)) }),
            None => self.inner.stop(pane),
        }
    }

    fn stop_for_relaunch<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        match self.refuse_stop.lock().unwrap().clone() {
            Some(why) => Box::pin(async move { Ok(Some(why)) }),
            None => self.inner.stop_for_relaunch(pane),
        }
    }

    fn prompt<'a>(&'a self, pane: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        if let Some(gate) = self.next_prompt.lock().unwrap().take() {
            return Box::pin(async move {
                gate.entered.send(text.to_owned()).unwrap();
                gate.result.await.unwrap()
            });
        }
        self.inner.prompt(pane, text)
    }

    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        self.inner.status(pane)
    }

    fn session_path(&self, pane: Option<&SessionPane>) -> Option<String> {
        self.inner.session_path(pane)
    }

    fn foreground<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        self.inner.foreground(pane)
    }

    fn is_main<'a>(&'a self, pane: &'a SessionPane) -> BoxFuture<'a, bool> {
        self.inner.is_main(pane)
    }

    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        self.inner.homes()
    }

    fn switch_model<'a>(
        &'a self,
        pane: &'a str,
        want: &'a SessionModel,
    ) -> BoxFuture<'a, SessionModel> {
        let next = self.next_switch.lock().unwrap().take();
        Box::pin(async move {
            let applied = match next {
                Some(Ok(applied)) => applied,
                Some(Err(error)) => return Err(error),
                None => return self.inner.switch_model(pane, want).await,
            };
            self.inner.switch_model(pane, &applied).await
        })
    }

    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>> {
        self.inner.live_model(pane)
    }

    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.inner.fresh_session(pane)
    }

    fn move_session<'a>(&'a self, pane: &'a str, dir: &'a str) -> BoxFuture<'a, String> {
        self.inner.move_session(pane, dir)
    }

    fn nodes(&self) -> Vec<crate::node::link::LiveNode> {
        let mut nodes = self.inner.nodes();
        nodes.extend(self.linked.lock().unwrap().iter().cloned());
        nodes
    }

    fn place<'a>(&'a self, session: &'a str, node: &'a str, replica: &'a str) -> BoxFuture<'a, ()> {
        self.inner.place(session, node, replica)
    }
}

/// The swarm and its fakes. Fields drop in order: the host before the world's dir that holds its socket.
struct Fx {
    swarm: Swarm,
    /// What `swarm.notify` was asked to deliver.
    notices: Arc<crate::notice::RecordingNotify>,
    rpc: Arc<Mutex<FakeRpc>>,
    sessions: Arc<Sessions>,
    _host: verb_support::Hosted,
    world: World,
}

impl Fx {
    fn new() -> Fx {
        Fx::over(Arc::new(Mutex::new(testdb())), |local| local)
    }

    /// The fixture on `db`, its sessions hosted by what `backend` makes of the fake host (the production
    /// `rpc::remote::Routed` over it, for a node).
    fn over(
        db: Arc<Mutex<Db>>,
        backend: impl FnOnce(
            Arc<dyn crate::rpc::backend::Backend>,
        ) -> Arc<dyn crate::rpc::backend::Backend>,
    ) -> Fx {
        let mut world = World::new();
        let root = world.root().canonicalize().unwrap();
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        world.env = world.env.clone().without("OVERLORD_SESSION");
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let catalog = world.state_dir().join(MODEL_CATALOG);
        std::fs::write(&catalog, json!({ "efforts": { (MODEL): [] } }).to_string()).unwrap();
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        let host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
        init_workspace(
            &db.lock().unwrap(),
            KEY,
            "Lead",
            T,
            &WorkspaceFields {
                model: Some(MODEL),
                name: Some("spawn garden"),
                home: Some("w"),
                cwd: Some(&repo.display().to_string()),
                pane: None,
            },
        )
        .unwrap();
        let sessions = Arc::new(Sessions {
            inner: RpcHost::new(
                backend(Arc::new(FakeHost::of(Arc::clone(&rpc)))),
                Arc::clone(&db),
            ),
            refuse_start: Mutex::new(None),
            refuse_stop: Mutex::new(None),
            next_prompt: Mutex::new(None),
            next_switch: Mutex::new(None),
            linked: Mutex::new(Vec::new()),
            db: Arc::clone(&db),
            env: world.env.clone(),
            mcp_at_start: Mutex::new(Vec::new()),
        });
        let notices = Arc::new(crate::notice::RecordingNotify::default());
        let swarm = Swarm {
            host: Arc::<Sessions>::clone(&sessions),
            notify: Arc::<crate::notice::RecordingNotify>::clone(&notices),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(CatalogModels {
                env: world
                    .env
                    .clone()
                    .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap()),
            }),
            clock: Arc::new(Frozen),
            env: world.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fx {
            swarm,
            notices,
            rpc,
            sessions,
            _host: host,
            world,
        }
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.swarm.db()
    }

    fn count(&self, sql: &str, params: impl rusqlite::Params) -> i64 {
        self.db()
            .conn()
            .query_row(sql, params, |r| r.get(0))
            .unwrap()
    }

    fn run(&self, sql: &str, params: impl rusqlite::Params) {
        self.db().conn().execute(sql, params).unwrap();
    }

    fn special(&self, profile: Profile) -> Option<Session> {
        live_standing(&self.db(), KEY, profile).unwrap()
    }

    /// The label of the home the host holds for `pane`, or none.
    fn label(&self, pane: &str) -> Option<String> {
        self.rpc
            .lock()
            .unwrap()
            .sessions
            .get(pane)
            .map(|c| c.label.clone())
    }

    /// Every start the host was asked for, as `launch` picks it.
    fn specs(&self) -> Vec<Value> {
        self.rpc
            .lock()
            .unwrap()
            .specs
            .iter()
            .map(|s| {
                json!({
                    "session": s["session"],
                    "appendSystemPrompt": s["appendSystemPrompt"],
                    "model": s["model"],
                    "thinking": s["thinking"],
                    "restore": s["restore"],
                })
            })
            .collect()
    }
}

// the overlord tools a spawned child finds

#[tokio::test]
async fn a_spawned_orchestrator_finds_the_orchestrator_tools_as_its_child_starts() {
    let fx = Fx::new();
    spawn_standing(&fx.swarm, KEY, Profile::Orchestrator, None)
        .await
        .unwrap();
    let found = fx.sessions.mcp_at_start.lock().unwrap().clone();
    let want = role_tools(&fx.world.env, Role::Orchestrator);
    assert!(
        want.contains("merge_call") && want.contains("merge_plan"),
        "{want:?}"
    );
    assert_eq!(found, vec![want]);
}

#[tokio::test]
async fn a_spawned_session_finds_the_builder_tools_as_its_child_starts() {
    let fx = Fx::new();
    spawn_session(&fx.swarm, KEY, None).await.unwrap();
    let found = fx.sessions.mcp_at_start.lock().unwrap().clone();
    let want = role_tools(&fx.world.env, Role::Builder);
    assert!(want.contains("subject_note"), "{want:?}");
    assert_eq!(found, vec![want]);
}

/// The text of the prompt file the host's `n`th start appended to the system prompt.
fn started_prompt(fx: &Fx, n: usize) -> String {
    let specs = fx.specs();
    let path = specs[n]["appendSystemPrompt"][0]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::read_to_string(path).unwrap()
}

#[tokio::test]
async fn a_spawned_documentalist_has_no_merge_tools_no_merge_procedure_and_the_truth_first_brief() {
    let fx = Fx::new();
    let spawned = spawn_ticket_session(&fx.swarm, KEY, None, Profile::Documentalist, None, None)
        .await
        .unwrap();
    let found = fx.sessions.mcp_at_start.lock().unwrap().clone();
    let want = role_tools(&fx.world.env, Role::Documentalist);
    assert!(
        want.contains("subject_note") && want.contains("subject_close"),
        "{want:?}"
    );
    for merge in [
        "merge_order",
        "merge_attach",
        "merge_update",
        "merge_cancel",
        "merge_admin_request",
    ] {
        assert!(
            !want.contains(merge),
            "a documentalist holds {merge}: {want:?}"
        );
    }
    assert_eq!(found, vec![want]);
    let row = crate::store::sessions::read_session(&fx.db(), KEY, &spawned.name)
        .unwrap()
        .unwrap();
    assert_eq!(row.profile, Some(Profile::Documentalist));
    assert_eq!(
        fx.label(&spawned.pane).as_deref(),
        Some(
            format!(
                "📝 spawn garden · {}",
                crate::swarm::panes::kebab(&spawned.name)
            )
            .as_str()
        )
    );
    let prompt = started_prompt(&fx, 0);
    assert!(prompt.contains("find the truth, NOT to please"), "{prompt}");
    assert!(!prompt.contains("<rule id=\"slot-roles\">"), "{prompt}");
    spawn_session(&fx.swarm, KEY, None).await.unwrap();
    assert!(
        started_prompt(&fx, 1).contains("<rule id=\"slot-roles\">"),
        "a worker reads the merge procedure"
    );
}

fn documentalist_dispatch<'a>(slug: &'a str, to: Option<&'a str>) -> Dispatch<'a> {
    Dispatch {
        to,
        slug,
        title: "Audit the guard",
        body: "Audit the guard's refusals and write the report.",
        repo: None,
        todos: &[],
        opened_by: None,
        follows: None,
        project: None,
        profile: Profile::Documentalist,
        custom: None,
        model: None,
        placement: &overlord_core::placement::NO_PLACEMENT_INPUTS,
    }
}

#[tokio::test]
async fn a_documentalist_ticket_has_a_scratch_directory_and_no_repository_worktree_or_branch() {
    let fx = Fx::new();
    let exec = overlord_core::exec::FakeExec::new();
    let out = dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &documentalist_dispatch("audit-guard", None),
    )
    .await
    .unwrap();
    assert_eq!(out["started"], true, "the direct prompt was acknowledged");
    let name = out["session"].as_str().unwrap().to_owned();
    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, "audit-guard").unwrap();
    assert_eq!(ticket.session.as_deref(), Some(name.as_str()));
    assert_eq!(
        (
            &ticket.repo,
            &ticket.worktree,
            &ticket.branch,
            crate::store::task_links::primary_pr(&fx.db(), KEY, "audit-guard").unwrap()
        ),
        (&None, &None, &None, None),
        "nothing to commit, push or merge"
    );
    let row = crate::store::sessions::read_session(&fx.db(), KEY, &name)
        .unwrap()
        .unwrap();
    assert_eq!(row.profile, Some(Profile::Documentalist));
    let sent = fx
        .rpc
        .lock()
        .unwrap()
        .calls
        .iter()
        .find(|c| c.starts_with(&format!("prompt {name} ")))
        .cloned();
    let text = sent
        .or_else(|| crate::swarm::start::pending(&fx.db(), KEY, "audit-guard").unwrap())
        .unwrap();
    assert!(text.contains("a scratch directory of your own"), "{text}");
    assert!(!text.contains("feat/audit-guard"), "{text}");
}

#[tokio::test]
async fn dispatch_pending_brief_failure_rolls_back_the_ticket_before_any_prompt() {
    let fx = Fx::new();
    fx.db()
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_brief BEFORE UPDATE OF pending_brief ON subjects
             WHEN NEW.pending_brief IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'fixture cannot store the brief'); END;",
        )
        .unwrap();

    let result = dispatch(
        &fx.swarm,
        &overlord_core::exec::FakeExec::new(),
        KEY,
        &documentalist_dispatch("audit-guard", None),
    )
    .await;
    assert!(
        matches!(&result, Err(e) if e.message().contains("fixture cannot store the brief")),
        "{result:?}"
    );
    assert_eq!(
        fx.count(
            "SELECT count(*) FROM subjects WHERE workspace=? AND slug='audit-guard'",
            [KEY],
        ),
        0,
        "an unstartable ticket must not survive the failed dispatch"
    );
    assert_eq!(
        fx.count(
            "SELECT count(*) FROM starting_tickets WHERE project=?",
            [KEY]
        ),
        0,
        "rollback cleanup must release the attempt's marker"
    );
    assert!(
        !fx.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| call.contains("[audit-guard]"))
    );
}

#[tokio::test]
async fn dispatch_ticket_readback_failure_rolls_back_the_already_prepared_start() {
    let fx = Fx::new();
    fx.db()
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER unreadable_ticket AFTER UPDATE OF pending_brief ON subjects
             WHEN NEW.pending_brief IS NOT NULL
             BEGIN
                 UPDATE subjects SET placement='!'
                 WHERE workspace=NEW.workspace AND slug=NEW.slug;
             END;",
        )
        .unwrap();

    let result = dispatch(
        &fx.swarm,
        &overlord_core::exec::FakeExec::new(),
        KEY,
        &documentalist_dispatch("audit-guard", None),
    )
    .await;
    assert!(
        matches!(&result, Err(e) if e.message().contains("expected value")),
        "{result:?}"
    );
    assert_eq!(
        fx.count(
            "SELECT count(*) FROM subjects WHERE workspace=? AND slug='audit-guard'",
            [KEY],
        ),
        0,
        "an error that triggers pre-record cleanup must leave nothing for the scheduler"
    );
    assert_eq!(
        fx.count(
            "SELECT count(*) FROM starting_tickets WHERE project=?",
            [KEY]
        ),
        0,
        "cleanup must release this attempt's marker even when the ticket cannot be read"
    );
    assert!(
        !fx.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| call.contains("[audit-guard]"))
    );
}

#[tokio::test]
async fn dispatch_not_ready_leaves_the_complete_brief_for_a_reopened_scheduler() {
    use crate::swarm::start::{pending, settle_sessions};

    const SLUG: &str = "audit-guard";
    let disk = World::new();
    let path = overlord_db::path_in(&disk.state_dir());
    let open = || Db::open(&path, &disk.env).unwrap();
    let fx = Fx::over(Arc::new(Mutex::new(open())), |local| local);
    let agent = spawn_ticket_session(&fx.swarm, KEY, None, Profile::Documentalist, None, None)
        .await
        .unwrap()
        .name;
    fx.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut(&agent)
        .unwrap()
        .settled = Some(false);
    let d = documentalist_dispatch(SLUG, Some(&agent));
    let out = dispatch(&fx.swarm, &overlord_core::exec::FakeExec::new(), KEY, &d)
        .await
        .unwrap();
    assert_eq!(out["started"], false);
    assert_eq!(out["subject"]["session"], agent);

    let reopened = Mutex::new(open());
    let brief = pending(&reopened.lock().unwrap(), KEY, SLUG)
        .unwrap()
        .unwrap();
    assert!(brief.starts_with("[audit-guard] Audit the guard"));
    assert!(brief.contains(d.body));
    assert!(brief.contains("a scratch directory of your own"));
    fx.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut(&agent)
        .unwrap()
        .settled = Some(true);
    let state = fx.world.state_dir();
    let settle = || settle_sessions(fx.sessions.as_ref(), &reopened, KEY, &state, &Frozen);
    assert_eq!(settle().await.unwrap(), [format!("{agent} started {SLUG}")]);
    assert!(settle().await.unwrap().is_empty());
    assert_eq!(pending(&reopened.lock().unwrap(), KEY, SLUG).unwrap(), None);
    let prompt = format!("prompt {agent} {brief}");
    assert_eq!(
        fx.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| *call == &prompt)
            .count(),
        1
    );
}

#[tokio::test]
async fn dispatch_definite_refusal_rearms_only_the_assignment_that_sent_it() {
    use crate::swarm::start::{pending, settle_sessions};

    const SLUG: &str = "audit-guard";
    for (change, replacement) in [
        ("", None),
        (
            "UPDATE subjects SET session=NULL WHERE slug='audit-guard';
             UPDATE subjects SET session=(SELECT name FROM sessions WHERE profile='documentalist')
              WHERE slug='audit-guard';",
            None,
        ),
        (
            "INSERT OR REPLACE INTO subjects (workspace, slug, session, created_ts, pending_brief)
             SELECT workspace, slug, session, created_ts, 'different start' FROM subjects WHERE slug='audit-guard';",
            Some("different start"),
        ),
    ] {
        let fx = Fx::new();
        let (entered, at_prompt) = oneshot::channel();
        let (finish, result) = oneshot::channel();
        *fx.sessions.next_prompt.lock().unwrap() = Some(PromptGate { entered, result });
        let exec = overlord_core::exec::FakeExec::new();
        let d = documentalist_dispatch(SLUG, None);
        let mut running = std::pin::pin!(dispatch(&fx.swarm, &exec, KEY, &d));
        let brief = tokio::select! {
            out = &mut running => panic!("dispatch returned without claiming its brief: {out:?}"),
            text = at_prompt => text.unwrap(),
        };
        assert_eq!(pending(&fx.db(), KEY, SLUG).unwrap(), None, "claimed before sending");
        let state = fx.world.state_dir();
        let settle = || settle_sessions(fx.sessions.as_ref(), &fx.swarm.db, KEY, &state, &Frozen);
        assert!(settle().await.unwrap().is_empty(), "scheduler cannot claim in flight");
        fx.db().conn().execute_batch(change).unwrap();
        finish.send(Err(Error::refused("fixture host did not send"))).unwrap();
        let out = running.await.unwrap();
        assert_eq!(out["started"], false);
        if change.is_empty() {
            assert_eq!(pending(&fx.db(), KEY, SLUG).unwrap().as_deref(), Some(brief.as_str()));
            let agent = out["session"].as_str().unwrap();
            assert_eq!(settle().await.unwrap(), [format!("{agent} started {SLUG}")]);
            assert_eq!(pending(&fx.db(), KEY, SLUG).unwrap(), None);
            assert!(settle().await.unwrap().is_empty());
            let prompt = format!("prompt {agent} {brief}");
            assert_eq!(
                fx.rpc.lock().unwrap().calls.iter()
                    .filter(|call| *call == &prompt)
                    .count(),
                1
            );
        } else {
            assert_eq!(pending(&fx.db(), KEY, SLUG).unwrap().as_deref(), replacement, "{change}");
            assert!(
                !fx.rpc.lock().unwrap().calls.iter().any(|call| call.starts_with("prompt ")),
                "{change}"
            );
        }
    }
}

#[tokio::test]
async fn dispatch_settle_claim_is_fresh_after_a_long_session_scan() {
    use crate::store::tickets::{NewTicket, add};
    use crate::swarm::start::{pending, set_pending, settle_sessions};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug, Default)]
    struct SlowScan(AtomicBool);

    impl Clock for SlowScan {
        fn now(&self) -> f64 {
            if self.0.swap(true, Ordering::Relaxed) {
                T + 600.0
            } else {
                T
            }
        }

        fn monotonic(&self) -> Duration {
            Frozen.monotonic()
        }

        fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
            Frozen.sleep(duration)
        }
    }

    const SLUG: &str = "audit-guard";
    const BRIEF: &str = "Retry this brief";
    let fx = Fx::new();
    let exec = overlord_core::exec::FakeExec::new();
    let result = dispatch(&fx.swarm, &exec, KEY, &documentalist_dispatch(SLUG, None))
        .await
        .unwrap();
    let agent = result["session"].as_str().unwrap();
    set_pending(&fx.db(), KEY, SLUG, BRIEF).unwrap();

    let (entered, at_prompt) = oneshot::channel();
    let (finish, result) = oneshot::channel();
    *fx.sessions.next_prompt.lock().unwrap() = Some(PromptGate { entered, result });
    let state = fx.world.state_dir();
    let clock = SlowScan::default();
    let mut settle = std::pin::pin!(settle_sessions(
        fx.sessions.as_ref(),
        &fx.swarm.db,
        KEY,
        &state,
        &clock,
    ));
    tokio::select! {
        out = &mut settle => panic!("settled without a start attempt: {out:?}"),
        text = at_prompt => assert_eq!(text.unwrap(), BRIEF),
    }
    let error = add(
        &fx.db(),
        KEY,
        &NewTicket {
            slug: "peer",
            session: Some(agent),
            ..NewTicket::default()
        },
        T + 600.0,
    )
    .unwrap_err();
    assert!(error.message().contains("whose start"), "{error}");

    finish
        .send(Err(Error::refused("fixture host did not send")))
        .unwrap();
    assert_eq!(settle.await.unwrap(), Vec::<String>::new());
    assert_eq!(
        pending(&fx.db(), KEY, SLUG).unwrap().as_deref(),
        Some(BRIEF)
    );
}

#[tokio::test]
async fn prompt_ack_dispatch_does_not_rearm_after_the_child_reads_the_ticket_then_exits() {
    use crate::rpc::on_runtime::OnRuntime;
    use crate::tests::rpc_support::{Fake, T0, recorded, supervisor};

    const SLUG: &str = "audit-guard";
    let fake = Fake::new().with("FAKE_AGENT_EXIT_PROMPT", "[audit-guard]");
    let clock = overlord_core::FakeClock::new(T0);
    let (supervisor, _, _) = supervisor(&fake, &clock, |_| {});
    let fx = Fx::over(Arc::new(Mutex::new(testdb())), move |_| {
        Arc::new(OnRuntime::new(
            Arc::new(supervisor),
            tokio::runtime::Handle::current(),
        ))
    });
    let out = dispatch(
        &fx.swarm,
        &overlord_core::exec::FakeExec::new(),
        KEY,
        &documentalist_dispatch(SLUG, None),
    )
    .await
    .unwrap();
    let prompts = recorded(&fake)
        .into_iter()
        .filter(|e| {
            e["type"] == "prompt"
                && e["message"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("[audit-guard]"))
        })
        .count();
    assert_eq!(
        prompts, 1,
        "the assigned child read the ticket brief exactly once"
    );
    assert_eq!(out["started"], false, "acknowledgment was lost");
    let db = fx.db();
    let ticket = crate::store::tickets::record_of(&db, KEY, SLUG).unwrap();
    assert_eq!(ticket.session.as_deref(), out["session"].as_str());
    assert_eq!(crate::swarm::start::pending(&db, KEY, SLUG).unwrap(), None);
}

#[tokio::test]
async fn a_dispatch_records_follows_and_inherits_the_followed_tickets_project_unless_it_names_one()
{
    let fx = Fx::new();
    let exec = overlord_core::exec::FakeExec::new();
    let pick = |key, title| Some(crate::store::projects::ProjectPick { key, title });
    let unknown = Dispatch {
        project: pick("graph", None),
        ..documentalist_dispatch("audit-graph", None)
    };
    let refused = dispatch(&fx.swarm, &exec, KEY, &unknown).await.unwrap_err();
    assert!(refused.message().contains("no project graph "), "{refused}");
    let first = Dispatch {
        project: pick("graph", Some("Tasks graph")),
        ..documentalist_dispatch("audit-graph", None)
    };
    dispatch(&fx.swarm, &exec, KEY, &first).await.unwrap();
    let next = Dispatch {
        follows: Some("audit-graph"),
        ..documentalist_dispatch("audit-graph-2", None)
    };
    dispatch(&fx.swarm, &exec, KEY, &next).await.unwrap();
    let other = Dispatch {
        follows: Some("audit-graph"),
        project: pick("other", Some("Other")),
        ..documentalist_dispatch("audit-graph-3", None)
    };
    dispatch(&fx.swarm, &exec, KEY, &other).await.unwrap();
    let read = |slug| {
        let t = crate::store::tickets::get(&fx.db(), KEY, slug).unwrap();
        (t.project, t.follows)
    };
    assert_eq!(read("audit-graph"), (Some("graph".to_owned()), None));
    assert_eq!(
        read("audit-graph-2"),
        (Some("graph".to_owned()), Some("audit-graph".to_owned())),
        "no project named: the followed ticket's"
    );
    assert_eq!(
        read("audit-graph-3"),
        (Some("other".to_owned()), Some("audit-graph".to_owned())),
        "a named project wins"
    );
}

/// A documentalist ticket `old` with a note saying it owns the edu proof, then `new` dispatched with `follows: old`
/// and `brief` as its body; `close_old` closes `old` in between.
async fn follow_with_brief(fx: &Fx, brief: &str, close_old: bool) -> (Value, String) {
    let exec = overlord_core::exec::FakeExec::new();
    let first = dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &documentalist_dispatch("recordings-to-gcs", None),
    )
    .await
    .unwrap();
    let old_session = first["session"].as_str().unwrap().to_owned();
    crate::store::notes::add_note(
        &fx.db(),
        KEY,
        "recordings-to-gcs",
        &old_session,
        "This ticket owns the edu proof of the upload.\nStill to do: nothing else.",
        T,
    )
    .unwrap();
    if close_old {
        crate::store::tickets::close(&fx.db(), KEY, "recordings-to-gcs", "Lead", "done", T)
            .unwrap();
    }
    let next = Dispatch {
        follows: Some("recordings-to-gcs"),
        body: brief,
        ..documentalist_dispatch("recordings-follow-up", None)
    };
    let out = dispatch(&fx.swarm, &exec, KEY, &next).await.unwrap();
    (out, old_session)
}

fn told(fx: &Fx, session: &str) -> Vec<String> {
    fx.notices
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(to, _)| to == session)
        .map(|(_, text)| text.clone())
        .collect()
}

#[tokio::test]
async fn a_continuation_repeating_an_open_predecessors_owned_check_gets_the_overlap_and_a_warning_and_tells_the_predecessor_once()
 {
    let fx = Fx::new();
    let (out, old) = follow_with_brief(
        &fx,
        "Prove it.\nRun the edu proof of the upload again.",
        false,
    )
    .await;
    assert_eq!(
        out["overlaps"],
        json!([{
            "note": "This ticket owns the edu proof of the upload.",
            "brief_line": "Run the edu proof of the upload again."
        }])
    );
    assert!(
        out["warning"]
            .as_str()
            .unwrap()
            .contains("recordings-to-gcs"),
        "{out}"
    );
    let sent = told(&fx, &old);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with(
            "[recordings-to-gcs] recordings-follow-up follows this ticket: say in a note what you still own; it owns the rest\nfrom overlord"
        ),
        "{}",
        sent[0]
    );
    assert!(
        sent[0].contains("Run the edu proof of the upload again."),
        "{}",
        sent[0]
    );
}

#[tokio::test]
async fn a_continuation_with_no_overlap_has_empty_overlaps_no_warning_and_still_tells_the_predecessor()
 {
    let fx = Fx::new();
    let (out, old) = follow_with_brief(&fx, "Write the changelog entry.", false).await;
    assert_eq!(out["overlaps"], json!([]));
    assert!(out.get("warning").is_none(), "{out}");
    let sent = told(&fx, &old);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(!sent[0].contains("overlaps its brief line"), "{}", sent[0]);
}

#[tokio::test]
async fn a_continuation_of_a_closed_predecessor_tells_nobody_and_reports_no_overlap() {
    let fx = Fx::new();
    let (out, old) = follow_with_brief(&fx, "Run the edu proof of the upload again.", true).await;
    assert_eq!(out["overlaps"], json!([]));
    assert!(out.get("warning").is_none(), "{out}");
    assert_eq!(told(&fx, &old), Vec::<String>::new());
}

#[tokio::test]
async fn a_worker_ticket_needs_a_repository_and_a_documentalist_one_does_not() {
    let fx = Fx::new();
    let exec = overlord_core::exec::FakeExec::new();
    let worker = Dispatch {
        profile: Profile::Worker,
        custom: None,
        ..documentalist_dispatch("fix-guard", None)
    };
    let refused = dispatch(&fx.swarm, &exec, KEY, &worker).await.unwrap_err();
    assert!(
        refused.message().contains("names no repository"),
        "{refused}"
    );
    dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &documentalist_dispatch("audit-guard", None),
    )
    .await
    .unwrap();
}

/// `generic`, made the way the main session makes it: a scratch custom role with the memory tools, no vault.
fn make_generic(fx: &Fx) -> crate::roles::CustomRole {
    crate::roles::set(
        &fx.db(),
        KEY,
        &crate::roles::RoleSet {
            name: "generic",
            description: "runs a task: no repository, no pull request",
            icon: Some("🧰"),
            placement: crate::roles::Placement::Scratch,
            tools: &[crate::roles::ToolGroup::Memory],
            vault: &[],
            model: None,
            prompt: "You are {{ W }}, a generic session: do the task with the tools and skills you have, report the result in your ticket note, and close the ticket with `subject_close` when done.",
            by: "Lead",
            now: T,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn a_generic_ticket_runs_in_a_scratch_directory_with_no_repository_worktree_or_slot_on_its_own_prompt()
 {
    let fx = Fx::new();
    let generic = make_generic(&fx);
    let exec = overlord_core::exec::FakeExec::new();
    let d = Dispatch {
        custom: Some(&generic),
        ..documentalist_dispatch("free-disk", None)
    };
    let out = dispatch(&fx.swarm, &exec, KEY, &d).await.unwrap();
    let name = out["session"].as_str().unwrap().to_owned();
    let ticket = crate::store::tickets::record_of(&fx.db(), KEY, "free-disk").unwrap();
    assert_eq!(
        (
            &ticket.repo,
            &ticket.worktree,
            &ticket.branch,
            crate::store::task_links::primary_pr(&fx.db(), KEY, "free-disk").unwrap()
        ),
        (&None, &None, &None, None),
        "no repository, worktree, branch or pull request"
    );
    let row = crate::store::sessions::read_session(&fx.db(), KEY, &name)
        .unwrap()
        .unwrap();
    assert_eq!(
        row.profile,
        Some(Profile::Documentalist),
        "it runs with the documentalist's standing, which the guard refuses the delivery cycle"
    );
    assert_eq!(
        crate::roles::session_role_name(&fx.db(), KEY, &name)
            .unwrap()
            .as_deref(),
        Some("generic")
    );
    assert!(
        fx.label(&row.pane.clone().unwrap())
            .unwrap()
            .starts_with("🧰 "),
        "its home shows the role's icon"
    );
    assert_eq!(
        fx.rpc.lock().unwrap().specs[0]["env"]["OVERLORD_PROFILE"],
        json!("documentalist"),
        "the guard reads the documentalist's standing: no commit, push, pull request or merge"
    );
    let prompt = started_prompt(&fx, 0);
    assert!(
        prompt.contains(&format!("You are {name}, a generic session")),
        "{prompt}"
    );
    assert!(
        !prompt.contains("find the truth, NOT to please"),
        "{prompt}"
    );
    assert!(!prompt.contains("<rule id=\"slot-roles\">"), "{prompt}");
    assert!(!prompt.contains("<rule id=\"gate\">"), "{prompt}");
    let tools = fx.sessions.mcp_at_start.lock().unwrap().clone();
    let tools = &tools[0];
    for kept in ["subject_note", "subject_close", "memory_retain"] {
        assert!(tools.contains(kept), "{kept}: {tools:?}");
    }
    for withheld in ["merge_order", "lens_set", "unlock_vault"] {
        assert!(!tools.contains(withheld), "{withheld}: {tools:?}");
    }

    let worker = spawn_session(&fx.swarm, KEY, None).await.unwrap();
    let refused = dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &Dispatch {
            custom: Some(&generic),
            ..documentalist_dispatch("free-disk-2", Some(&worker.name))
        },
    )
    .await
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("is a worker session and this ticket is for a generic one"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_ticket_goes_only_to_a_session_of_its_own_profile() {
    let fx = Fx::new();
    let exec = overlord_core::exec::FakeExec::new();
    let spare = spawn_session(&fx.swarm, KEY, None).await.unwrap();
    let refused = dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &documentalist_dispatch("audit-guard", Some(&spare.name)),
    )
    .await
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("is a worker session and this ticket is for a documentalist one"),
        "{refused}"
    );
}
// boot retirement of legacy rows

/// At boot, every scout and triager row a release with those sessions left is retired the way a session is (its home
/// closed, its brief deleted) and its row deleted; once.
#[tokio::test]
async fn the_boot_retires_every_legacy_scout_and_triager_once() {
    let fx = Fx::new();
    let cwd = fx.world.root().join("repo").display().to_string();
    let brief = fx.world.root().join("old-owl.md");
    std::fs::write(&brief, "brief").unwrap();
    for (name, profile) in [("OldOwl", "scout"), ("OldTia", "triager")] {
        fx.swarm.host.open_home(&cwd, name, name).await.unwrap();
        fx.run(
            "INSERT INTO sessions (workspace, name, profile, pane, brief, created_ts)
             VALUES (?1, ?2, ?3, ?2, ?4, ?5)",
            rusqlite::params![KEY, name, profile, brief.display().to_string(), T],
        );
    }
    assert!(fx.label("OldOwl").is_some() && fx.label("OldTia").is_some());
    let forgotten = Mutex::new(Vec::new());
    let forget = |pane: &str| forgotten.lock().unwrap().push(pane.to_owned());
    let retired = crate::swarm::legacy::retire_legacy_roles(&fx.swarm, &forget)
        .await
        .unwrap();
    assert_eq!(retired, [format!("{KEY} OldOwl"), format!("{KEY} OldTia")]);
    assert_eq!(
        fx.count(
            "SELECT COUNT(*) FROM sessions WHERE workspace=? AND profile IN ('scout','triager')",
            [KEY]
        ),
        0
    );
    // Their homes are closed, so the host holds nothing to resume, and nothing was started for them.
    assert!(fx.label("OldOwl").is_none() && fx.label("OldTia").is_none());
    assert!(
        fx.specs()
            .iter()
            .all(|s| s["session"] != "OldOwl" && s["session"] != "OldTia")
    );
    assert!(!brief.exists());
    assert_eq!(*forgotten.lock().unwrap(), ["OldOwl", "OldTia"]);
    assert!(
        crate::swarm::legacy::retire_legacy_roles(&fx.swarm, &forget)
            .await
            .unwrap()
            .is_empty(),
        "idempotent"
    );
}

/// A legacy home whose stop fails still leaves the hosting: the boot's `forget` drops the entry the resume would
/// relaunch, and the row goes.
#[tokio::test]
async fn the_boot_drops_a_legacy_home_from_the_hosting_even_when_its_stop_fails() {
    let fx = Fx::new();
    let cwd = fx.world.root().join("repo").display().to_string();
    fx.swarm
        .host
        .open_home(&cwd, "OldOwl", "OldOwl")
        .await
        .unwrap();
    fx.run(
        "INSERT INTO sessions (workspace, name, profile, pane, created_ts)
         VALUES (?1, 'OldOwl', 'scout', 'OldOwl', ?2)",
        rusqlite::params![KEY, T],
    );
    *fx.sessions.refuse_stop.lock().unwrap() = Some("OldOwl did not exit".to_owned());
    // The fake host's homes stand for the hosting's store: what is left there is what the boot would resume.
    let forget = |pane: &str| {
        fx.rpc.lock().unwrap().sessions.remove(pane);
    };
    let retired = crate::swarm::legacy::retire_legacy_roles(&fx.swarm, &forget)
        .await
        .unwrap();
    assert_eq!(retired, [format!("{KEY} OldOwl")]);
    assert!(fx.label("OldOwl").is_none());
    assert_eq!(
        fx.count(
            "SELECT COUNT(*) FROM sessions WHERE workspace=? AND name='OldOwl'",
            [KEY]
        ),
        0
    );
}
