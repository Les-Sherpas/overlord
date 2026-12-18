//! The reviewer pool's spawn and stop, and the boot retirement of legacy scout and triager rows: the home each
//! opens, the child it starts and the rows it writes. Each case runs on `testdb()`, the fake
//! session host on the world's socket behind `RpcHost` (the production backend), and a clock frozen at `T` whose sleep returns at once, as TS's `now` and `sleep` do.
//!
//! Changed: TS injects `cron add` and `cron rm` (`world.add`, the `rm` fakes) and reads what they were asked; Rust's
//! spawn and retire call `cron::index::{add, rm}` themselves, so the cases read the `crons` rows and the `cron_changes`
//! rows each call publishes instead. `FakeSessions.refuseStart` is a host over `RpcHost` that refuses `start`. The
//! workspace's directory is a plain directory: no spawn step reads its git remote.
#![allow(clippy::assert_is_empty)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::caller::profile_in;
use crate::cli::tools::{Role, for_role, tools};
use crate::orchestrator::keep::spawn_standing;
use crate::profile::Profile;
use crate::reviewer::pool::spawn_reviewer;
use crate::rpc::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, RpcHost, SessionHost, SessionPane};
use crate::store::sessions::{Session, by_instance};
use crate::store::tokens::{TokenOwner, token_owner};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch};
use crate::swarm::models::SessionModels;
use crate::swarm::sessions_life::{spawn_session, spawn_ticket_session};
use crate::swarm::tickets::TicketHooks;
use crate::tests::verb_support;

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};

mod orchestrator_keep;
mod placement_guard;
mod placement_nodes;
mod reviewer_restart;
mod reviewers_pass;
mod schedules;

const KEY: &str = "/test/spawn";
const T: f64 = 1_800_000_000.0;
const MODEL: &str = "openrouter/deepseek/deepseek-v4.1-flash-1017";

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

/// The agent's model resolution: every selector runs as itself; no session records anything.
#[derive(Debug)]
struct FakeModels;

impl SessionModels for FakeModels {
    fn resolve<'a>(&'a self, selector: &'a str) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move {
            Ok(SessionModel {
                model: selector.to_owned(),
                thinking: None,
            })
        })
    }

    fn record(&self, _: &Path, _: &SessionModel, _: f64) -> Result<Vec<String>, Error> {
        Ok(Vec::new())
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
    linked: Mutex<Vec<crate::node::link::LiveNode>>,
    db: Arc<Mutex<Db>>,
    env: Env,
    mcp_at_start: Mutex<Vec<BTreeSet<String>>>,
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

    fn switch_model<'a>(&'a self, pane: &'a str, want: &'a SessionModel) -> BoxFuture<'a, ()> {
        self.inner.switch_model(pane, want)
    }

    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.inner.fresh_session(pane)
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
            linked: Mutex::new(Vec::new()),
            db: Arc::clone(&db),
            env: world.env.clone(),
            mcp_at_start: Mutex::new(Vec::new()),
        });
        let swarm = Swarm {
            host: Arc::<Sessions>::clone(&sessions),
            notify: Arc::new(crate::notice::RecordingNotify::default()),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(FakeModels),
            clock: Arc::new(Frozen),
            env: world.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fx {
            swarm,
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

    fn special(&self, profile: Profile, instance: Option<&str>) -> Option<Session> {
        by_instance(&self.db(), KEY, profile, instance).unwrap()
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
                    "restore": s["restore"],
                })
            })
            .collect()
    }

    /// The `cron_changes` rows `cron add` and `cron rm` published: how many times either was called.
    fn changes(&self) -> i64 {
        self.count("SELECT COUNT(*) FROM cron_changes", [])
    }
}

/// The first `{word}` placeholder left in a brief, if any.
fn placeholder(text: &str) -> Option<&str> {
    text.split('{').skip(1).find_map(|rest| {
        let inner = &rest[..rest.find('}')?];
        (!inner.is_empty() && inner.chars().all(|c| c.is_ascii_alphabetic() || c == '_'))
            .then_some(inner)
    })
}

// reviewer spawn

#[tokio::test]
async fn opens_a_home_per_slot_on_the_reviewer_brief_and_starts_it_as_the_newest_idle_no_session_no_cron()
 {
    let fx = Fx::new();
    let name = spawn_reviewer(&fx.swarm, KEY, "2", None).await.unwrap();

    let row = fx.special(Profile::Reviewer, Some("2")).unwrap();
    assert_eq!(row.name, name);
    assert_eq!(
        fx.label(row.home.as_deref().unwrap_or_default()).as_deref(),
        Some("🔍 spawn garden · reviewer:2")
    );
    let brief = std::fs::read_to_string(row.brief.as_deref().unwrap_or_default()).unwrap();
    assert!(
        brief.contains(&format!("You are {name}, a reviewer of a swarm")),
        "{brief}"
    );
    assert!(brief.contains("your slot `2`"), "{brief}");
    assert_eq!(placeholder(&brief), None);
    assert_eq!(fx.changes(), 0);
    let idle: f64 = fx
        .db()
        .conn()
        .query_row(
            "SELECT idle_ts FROM sessions WHERE profile='reviewer' AND workspace=? AND instance='2'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(idle, T);
    assert_eq!(
        fx.count(
            "SELECT COUNT(*) FROM sessions WHERE workspace=? AND name=? AND profile='worker'",
            [KEY, name.as_str()]
        ),
        0
    );
}

const OLD_MODEL: &str = "openrouter/other/old-model";

#[tokio::test]
async fn a_slot_whose_recorded_pane_still_runs_is_refused_and_one_whose_pane_is_gone_starts_on_its_role_s_model()
 {
    let fx = Fx::new();
    let name = spawn_reviewer(&fx.swarm, KEY, "1", Some(OLD_MODEL))
        .await
        .unwrap();
    let old = fx.special(Profile::Reviewer, Some("1")).unwrap();
    let pane = old.pane.clone().unwrap();
    assert_eq!(old.model.as_deref(), Some(OLD_MODEL));
    let homes = fx.rpc.lock().unwrap().sessions.len();

    let err = spawn_reviewer(&fx.swarm, KEY, "1", None).await.unwrap_err();
    assert!(
        err.message().contains(&format!(
            "workspace {KEY} already has a live reviewer for 1 {name} in {pane}"
        )),
        "{}",
        err.message()
    );
    let kept = fx.special(Profile::Reviewer, Some("1")).unwrap();
    assert_eq!((kept.name, kept.pane), (name, Some(pane.clone())));
    assert_eq!(fx.rpc.lock().unwrap().sessions.len(), homes);

    fx.rpc.lock().unwrap().sessions.remove(&pane);
    let again = spawn_reviewer(&fx.swarm, KEY, "1", None).await.unwrap();
    let row = fx.special(Profile::Reviewer, Some("1")).unwrap();
    assert_eq!(row.name, again);
    assert_eq!(
        row.model.as_deref(),
        Some(MODEL),
        "a new session starts on its role's model (the main session's here), not the replaced row's {OLD_MODEL}"
    );
}

// the overlord tools a spawned child finds

#[tokio::test]
async fn a_spawned_reviewer_finds_the_reviewer_tools_as_its_child_starts() {
    let fx = Fx::new();
    spawn_reviewer(&fx.swarm, KEY, "1", None).await.unwrap();
    let found = fx.sessions.mcp_at_start.lock().unwrap().clone();
    let want = role_tools(&fx.world.env, Role::Reviewer);
    assert!(want.contains("review_verdict"), "{want:?}");
    assert_eq!(found, vec![want]);
}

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
            vault: false,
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
    for withheld in ["merge_order", "lens_set", "credential_grant"] {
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
/// closed, its brief deleted) and its row deleted; once, and the reviewers stay.
#[tokio::test]
async fn the_boot_retires_every_legacy_scout_and_triager_once_and_leaves_the_reviewers() {
    let fx = Fx::new();
    let reviewer = spawn_reviewer(&fx.swarm, KEY, "1", None).await.unwrap();
    let cwd = fx.world.root().join("repo").display().to_string();
    let brief = fx.world.root().join("old-owl.md");
    std::fs::write(&brief, "brief").unwrap();
    for (name, profile) in [("OldOwl", "scout"), ("OldTia", "triager")] {
        fx.swarm.host.open_home(&cwd, name, name).await.unwrap();
        fx.run(
            "INSERT INTO sessions (workspace, name, profile, instance, pane, brief, created_ts)
             VALUES (?1, ?2, ?3, NULL, ?2, ?4, ?5)",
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
    assert_eq!(
        fx.count(
            "SELECT COUNT(*) FROM sessions WHERE workspace=? AND name=?",
            [KEY, reviewer.as_str()]
        ),
        1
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
        "INSERT INTO sessions (workspace, name, profile, instance, pane, created_ts)
         VALUES (?1, 'OldOwl', 'scout', NULL, 'OldOwl', ?2)",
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
