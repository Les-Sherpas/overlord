//! `restore`, `snapshot`, `aside`, `reassign` and the wait declarations: the TS restore, snapshot, aside and
//! snapshot-daemon tests, under the light ticket model. Each case runs on `testdb()`, the in-memory fake session host
//! and a clock fixed at `T0`; the CLI cases run `overlord` in this process.
#![allow(clippy::assert_is_empty, clippy::unnecessary_wraps)]

use crate::tests::api_support::FakeBackend;
use crate::tests::notice_support::Told;
use crate::tests::verb_support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::daemon::boot::Restore as _;
use crate::profile::Profile;
use crate::rpc::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, RpcHost, SessionHost, SessionPane};
use crate::store::sessions::session_file_of;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::tokens::{TokenOwner, mint_session_token, token_owner};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::aside::{AsideRequest, aside, aside_line};
use crate::swarm::models::CatalogModels;
use crate::swarm::reassign::{ReassignTo, reassign_ticket};
use crate::swarm::restart::{AdoptProfile, AdoptTarget, adopt_pane};
use crate::swarm::restore::{
    BootRestore, RESTORE_LOCK, SEED_FILE, restore, restore_one, restore_workspace,
};
use crate::swarm::snapshot::snapshot;
use crate::swarm::start::{pending, start_prompt};
use crate::swarm::tickets::TicketHooks;
use overlord_core::clock::Clock;
use overlord_core::{Error, FixedClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

struct Fixture {
    swarm: Swarm,
    told: Arc<Told>,
    rpc: Arc<Mutex<FakeRpc>>,
    _host: verb_support::Hosted,
    world: World,
}

impl Fixture {
    fn new(seed: impl FnOnce(&Db)) -> Fixture {
        let world = World::new();
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("Lead"),
                home: Some("Lead"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        seed(&db);
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        let host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
        let db = Arc::new(Mutex::new(db));
        let told = Arc::new(Told::default());
        let swarm = Swarm {
            host: Arc::new(RpcHost::new(
                Arc::new(FakeHost::of(Arc::clone(&rpc))),
                Arc::clone(&db),
            )),
            notify: Arc::<Told>::clone(&told),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(CatalogModels {
                env: world.env.clone(),
            }),
            clock: Arc::new(FixedClock::new(T0)),
            env: world.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fixture {
            swarm,
            told,
            rpc,
            _host: host,
            world,
        }
    }

    fn state(&self) -> PathBuf {
        self.world.state_dir()
    }

    fn with_efforts(mut self, efforts: &Value) -> Self {
        let catalog = self.state().join("restore-catalog.json");
        std::fs::write(&catalog, json!({ "efforts": efforts }).to_string()).unwrap();
        self.swarm.models = Arc::new(CatalogModels {
            env: self
                .swarm
                .env
                .clone()
                .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap()),
        });
        self
    }

    /// A file on disk under the world, its path.
    fn file(&self, name: &str) -> String {
        let path = self.world.root().join(name);
        std::fs::write(&path, "{}").unwrap();
        path.display().to_string()
    }

    fn exec(&self, sql: &str, params: impl rusqlite::Params) {
        self.swarm.db().conn().execute(sql, params).unwrap();
    }

    /// The same swarm on a socket nobody listens at: the session host does not answer.
    fn unreachable(mut self) -> Fixture {
        self.swarm.host = Arc::new(RpcHost::new(
            Arc::new(FakeHost::down()),
            Arc::clone(&self.swarm.db),
        ));
        self
    }
}

/// A clock whose sleeps end at once.
#[derive(Debug)]
struct NoWait;

impl Clock for NoWait {
    fn now(&self) -> f64 {
        T0
    }

    fn monotonic(&self) -> Duration {
        Duration::ZERO
    }

    fn sleep(&self, _: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(async {})
    }
}

/// A session host that lists its homes but answers `Unavailable` for each session in `deaf`: it opens no home for it
/// and reports no pane of it. `closing`: it refuses every start, as overlordd does while it stops its sessions.
#[derive(Debug)]
struct Deaf {
    inner: RpcHost,
    deaf: Vec<&'static str>,
    closing: bool,
}

impl Deaf {
    fn hears(&self, name: &str) -> Result<(), Error> {
        if self.deaf.contains(&name) {
            return Err(Error::Unavailable(format!("no answer for {name}")));
        }
        Ok(())
    }
}

impl SessionHost for Deaf {
    fn open_home<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        session: &'a str,
    ) -> BoxFuture<'a, Home> {
        match self.hears(session) {
            Ok(()) => self.inner.open_home(cwd, label, session),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn start<'a>(&'a self, pane: &'a str, launch: &'a Launch) -> BoxFuture<'a, ()> {
        if self.closing {
            return Box::pin(async move {
                Err(Error::refused(format!(
                    "rpc {pane}: overlordd is stopping its sessions to restart"
                )))
            });
        }
        self.inner.start(pane, launch)
    }

    fn stop<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        self.inner.stop(pane)
    }

    fn stop_for_relaunch<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        self.inner.stop_for_relaunch(pane)
    }

    fn prompt<'a>(&'a self, pane: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        self.inner.prompt(pane, text)
    }

    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        match self.hears(pane) {
            Ok(()) => self.inner.status(pane),
            Err(e) => Box::pin(async move { Err(e) }),
        }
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
        self.inner.switch_model(pane, want)
    }

    fn fresh_session<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, String> {
        self.inner.fresh_session(pane)
    }
}

impl Fixture {
    /// The same swarm on a session host deaf to `deaf`, and on a clock that never waits.
    fn deaf_to(mut self, deaf: &[&'static str]) -> Fixture {
        self.swarm.host = Arc::new(Deaf {
            inner: RpcHost::new(
                Arc::new(FakeHost::of(Arc::clone(&self.rpc))),
                Arc::clone(&self.swarm.db),
            ),
            deaf: deaf.to_vec(),
            closing: false,
        });
        self.swarm.clock = Arc::new(NoWait);
        self
    }

    /// The same swarm on a session host that refuses every start: overlordd stopping its sessions to restart.
    fn closing(mut self) -> Fixture {
        self.swarm.host = Arc::new(Deaf {
            inner: RpcHost::new(
                Arc::new(FakeHost::of(Arc::clone(&self.rpc))),
                Arc::clone(&self.swarm.db),
            ),
            deaf: Vec::new(),
            closing: true,
        });
        self
    }

    /// How many tokens prove `name` now.
    fn live_tokens(&self, name: &str) -> i64 {
        self.swarm
            .db()
            .conn()
            .query_row(
                "SELECT count(*) FROM client_tokens WHERE session=? AND revoked_ts IS NULL",
                [name],
                |r| r.get(0),
            )
            .unwrap()
    }
}

fn session(db: &Db, name: &str, pane: Option<&str>) {
    add_worker(
        db,
        KEY,
        NewSession {
            name,
            pane,
            home: pane,
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
}

fn ticket(db: &Db, slug: &str, session: Option<&str>) {
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES (?, ?, 'Title', ?, ?)",
            rusqlite::params![KEY, slug, session, T0],
        )
        .unwrap();
}

// ---- snapshot ----

#[tokio::test]
async fn snapshot_records_each_sessions_session_file_and_a_second_pass_records_nothing() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Lead");
        rpc.child("Ann");
    }
    let recorded = snapshot(&f.swarm).await.unwrap();
    let names: Vec<_> = recorded
        .iter()
        .map(|r| (r.session.as_str(), r.session_file.as_str()))
        .collect();
    assert_eq!(names, [("Lead", "/s/Lead.jsonl"), ("Ann", "/s/Ann.jsonl")]);
    assert_eq!(
        session_file_of(&f.swarm.db(), KEY, "Ann")
            .unwrap()
            .as_deref(),
        Some("/s/Ann.jsonl")
    );
    assert!(snapshot(&f.swarm).await.unwrap().is_empty());
}

#[tokio::test]
async fn snapshot_ignores_a_home_its_row_does_not_name_a_gone_home_and_a_home_with_no_agent() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("%3"));
        session(db, "Bob", Some("Bob"));
        session(db, "Cid", Some("Cid"));
    });
    f.exec("UPDATE sessions SET home='h1' WHERE name='Ann'", []);
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("%3");
        rpc.child("Cid").running = false;
    }
    assert!(snapshot(&f.swarm).await.unwrap().is_empty());
}

#[tokio::test]
async fn snapshot_records_nothing_this_tick_when_the_session_host_does_not_answer() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    let f = f.unreachable();
    assert!(snapshot(&f.swarm).await.unwrap().is_empty());
}

// ---- restore ----

#[tokio::test]
async fn restore_leaves_a_running_session_alone_keeping_its_token() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    let brief = f.file("ann-brief.md");
    f.exec(
        "UPDATE sessions SET brief=? WHERE name='Ann'",
        [brief.as_str()],
    );
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ann");
        rpc.child("Lead");
    }
    let held = mint_session_token(&f.swarm.db(), KEY, "Ann", 1.0).unwrap();
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    assert_eq!(
        token_owner(&f.swarm.db(), &held).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Ann".to_owned()
        })
    );
    let w = &out.workspaces[0];
    assert_eq!(
        w.sessions.as_ref().unwrap()[0].action,
        "left: overlord runs there"
    );
    assert_eq!(w.main.as_ref().unwrap().action, "left: overlord runs there");
    assert!(w.failed.is_none());
    let again = restore(&f.swarm, Duration::ZERO).await.unwrap();
    assert!(again.workspaces[0].failed.is_none());
    assert!(
        !f.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("start"))
    );
}

#[tokio::test]
async fn a_start_the_host_refuses_keeps_the_token_the_session_already_holds() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann"))).closing();
    // The token Ann's stored spec holds: the one a supervisor that resumes her hands her again.
    let held = mint_session_token(&f.swarm.db(), KEY, "Ann", 1.0).unwrap();
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let action = &out.workspaces[0].sessions.as_ref().unwrap()[0].action;
    assert!(action.contains("stopping its sessions"), "{action}");
    assert_eq!(
        token_owner(&f.swarm.db(), &held).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Ann".to_owned()
        })
    );
}

#[tokio::test]
async fn a_start_hands_the_session_a_token_that_replaces_its_earlier_one() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    f.rpc.lock().unwrap().child("Lead");
    let held = mint_session_token(&f.swarm.db(), KEY, "Ann", 1.0).unwrap();
    restore(&f.swarm, Duration::ZERO).await.unwrap();
    let given = f.rpc.lock().unwrap().specs[0]["env"]["OVERLORD_TOKEN"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(token_owner(&f.swarm.db(), &held).unwrap(), None);
    assert_eq!(
        token_owner(&f.swarm.db(), &given).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Ann".to_owned()
        })
    );
    assert_eq!(f.live_tokens("Ann"), 1);
}

#[tokio::test]
async fn restore_never_starts_a_node_s_session_here_and_its_token_keeps_proving_it() {
    let f = Fixture::new(|db| {
        crate::store::sessions::add_node_session(
            db,
            KEY,
            "Remote",
            "laptop-work-fpwffdbk",
            None,
            T0,
        )
        .unwrap();
    });
    f.rpc.lock().unwrap().child("Lead");
    let held = mint_session_token(&f.swarm.db(), KEY, "Remote", 1.0).unwrap();
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    assert!(
        out.workspaces[0].sessions.as_ref().unwrap().is_empty(),
        "{:?}",
        out.workspaces[0].sessions
    );
    let e = restore_one(&f.swarm, KEY, "Remote").await.unwrap_err();
    assert!(
        e.message().starts_with(
            "Remote runs on node laptop-work-fpwffdbk: it is not brought back on this machine"
        ),
        "{}",
        e.message()
    );
    let calls = f.rpc.lock().unwrap().calls.clone();
    assert!(
        !calls.iter().any(|c| c.ends_with("Remote")),
        "no home or start of Remote on this machine: {calls:?}"
    );
    assert_eq!(
        token_owner(&f.swarm.db(), &held).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Remote".to_owned()
        }),
        "the node's child keeps its token"
    );
}

#[tokio::test]
async fn restore_starts_a_session_on_its_session_file_else_fresh_on_its_prompt_file() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        session(db, "Cid", Some("Cid"));
    });
    let session = f.file("ann.jsonl");
    let brief = f.file("bob-brief.md");
    f.exec(
        "UPDATE sessions SET session_file=?, model='m1' WHERE workspace=? AND name='Ann'",
        rusqlite::params![session, KEY],
    );
    f.exec(
        "UPDATE sessions SET session_file='/gone.jsonl', brief=? WHERE workspace=? AND name='Bob'",
        rusqlite::params![brief, KEY],
    );
    f.rpc.lock().unwrap().child("Lead");
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let sessions = out.workspaces[0].sessions.clone().unwrap();
    assert_eq!(sessions[0].action, "started: session");
    assert_eq!(sessions[1].action, "started: fresh session");
    assert_eq!(sessions[2].action, "started: fresh session");
    let rpc = f.rpc.lock().unwrap();
    let ann = &rpc.specs[0];
    assert_eq!(ann["restore"], json!(session));
    assert_eq!(ann["model"], json!("m1"));
    // Bob starts fresh on his prompt file: the common prompt, then his brief.
    let prompt = rpc.specs[1]["appendSystemPrompt"][0].as_str().unwrap();
    assert!(prompt.ends_with("/sessions/bob.md"), "{prompt}");
    assert!(
        std::fs::read_to_string(prompt)
            .unwrap()
            .ends_with(&std::fs::read_to_string(&brief).unwrap())
    );
    drop(rpc);
    // A restored session's name is reserved for good.
    let reserved: i64 = f
        .swarm
        .db()
        .conn()
        .query_row(
            "SELECT count(*) FROM session_names WHERE name IN ('Ann', 'Bob', 'Cid')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reserved, 3);
}

#[tokio::test]
async fn restore_starts_a_main_with_no_live_home_on_a_fresh_session_in_a_home_it_opens() {
    let model = "openai-codex/gpt-6.2-sol";
    let f = Fixture::new(|db| {
        crate::role_models::write_lead_selector(db, KEY, "anthropic/claude-opus-5.5:low", T0)
            .unwrap();
        crate::store::sessions::write_model(db, KEY, "Lead", Some(model), Some("persistent"))
            .unwrap();
    })
    .with_efforts(&json!({ (model): ["persistent"] }));
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let main_session = out.workspaces[0].main.clone().unwrap();
    assert_eq!(main_session.action, "started: fresh session");
    let rpc = f.rpc.lock().unwrap();
    assert!(rpc.calls.contains(&"home Lead".to_owned()));
    assert_eq!(rpc.sessions["Lead"].label, format!("🧭 main · {KEY}"));
    assert_eq!(rpc.specs[0]["model"], model);
    assert_eq!(rpc.specs[0]["thinking"], "persistent");
}

#[tokio::test]
async fn restore_refuses_unavailable_exact_choices_without_touching_running_children() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, 'Orc', 'orchestrator', ?)",
                rusqlite::params![KEY, T0],
            )
            .unwrap();
        for name in ["Ann", "Bob", "Orc"] {
            crate::store::sessions::write_model(db, KEY, name, Some("p/m:high"), None).unwrap();
        }
        crate::store::sessions::write_model(db, KEY, "Lead", Some("p/m"), Some("persistent"))
            .unwrap();
    })
    .with_efforts(&json!({ "p/m": ["high"] }));
    let pid = f.rpc.lock().unwrap().child("Bob").pid;

    let out = restore_workspace(&f.swarm, KEY).await.unwrap();
    let workers = out.sessions.unwrap();
    let ann = workers.iter().find(|row| row.name == "Ann").unwrap();
    let bob = workers.iter().find(|row| row.name == "Bob").unwrap();
    let orc = out.orchestrator.unwrap();
    let lead = out.main.unwrap();
    for row in [ann, &orc] {
        assert!(
            row.action
                .starts_with("skipped: Refused: unknown model 'p/m:high'"),
            "{}: {}",
            row.name,
            row.action,
        );
    }
    assert_eq!(bob.action, "left: overlord runs there");
    assert!(
        lead.action.contains("does not offer effort 'persistent'"),
        "{}",
        lead.action,
    );
    let rpc = f.rpc.lock().unwrap();
    assert!(rpc.calls.is_empty(), "{:?}", rpc.calls);
    assert_eq!(rpc.sessions["Bob"].pid, pid);
    assert!(rpc.sessions["Bob"].running);
}

#[tokio::test]
async fn restore_skips_a_stopped_workspace_and_restore_one_refuses_its_session() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    f.exec(
        "UPDATE workspaces SET stopped_ts=? WHERE key=?",
        rusqlite::params![T0, KEY],
    );
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    assert_eq!(
        out.workspaces[0].skipped.as_deref(),
        Some("stopped by `overlord stop`: `overlord restart` brings its main session back")
    );
    let e = restore_one(&f.swarm, KEY, "Ann").await.unwrap_err();
    assert_eq!(
        e.message(),
        "workspace '/test/workspace' is stopped: restart it before bringing Ann back"
    );
    assert!(f.rpc.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn restore_returns_busy_while_another_pass_holds_the_lock() {
    let f = Fixture::new(|_| {});
    let held = overlord_core::state::open_lock_file(&f.state().join(RESTORE_LOCK)).unwrap();
    held.try_lock().unwrap();
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    assert_eq!(out.busy.as_deref(), Some("already running"));
    assert!(out.workspaces.is_empty());
    let e = restore_one(&f.swarm, KEY, "Ann").await.unwrap_err();
    assert_eq!(
        e.message(),
        "a restore pass is running; Ann is brought back by it"
    );
    drop(held);
    assert!(
        restore(&f.swarm, Duration::ZERO)
            .await
            .unwrap()
            .busy
            .is_none()
    );
}

#[tokio::test]
async fn restore_fails_the_pass_when_the_session_host_cannot_be_reached() {
    let f = Fixture::new(|_| {});
    let f = f.unreachable();
    let e = restore(&f.swarm, Duration::ZERO).await.unwrap_err();
    assert!(
        e.message().starts_with("session host unreachable: "),
        "{}",
        e.message()
    );
}

#[tokio::test]
async fn a_pass_where_the_session_host_answers_for_no_session_is_failed_so_boot_retries_it() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann"))).deaf_to(&["Ann", "Lead"]);
    let out = restore_workspace(&f.swarm, KEY).await.unwrap();
    assert_eq!(
        out.failed.as_deref(),
        Some("the session host did not answer for any session")
    );
    let ann = &out.sessions.as_ref().unwrap()[0];
    assert_eq!(ann.backend_error, Some(true));
    assert!(
        ann.action.starts_with("skipped: Unavailable: "),
        "{}",
        ann.action
    );
    // What the boot loop reads: a workspace holding `failed` makes it restore again.
    let booted = BootRestore.restore(&f.swarm).await.unwrap();
    assert_eq!(booted.workspaces.len(), 1);
    assert_eq!(booted.workspaces[0]["key"], KEY);
    assert_eq!(
        booted.workspaces[0]["failed"],
        "the session host did not answer for any session"
    );
}

#[tokio::test]
async fn a_pass_where_one_session_answers_is_not_failed() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann"))).deaf_to(&["Ann"]);
    f.rpc.lock().unwrap().child("Lead");
    let out = restore_workspace(&f.swarm, KEY).await.unwrap();
    assert!(out.failed.is_none());
    let ann = &out.sessions.as_ref().unwrap()[0];
    assert_eq!(ann.backend_error, Some(true));
    assert_eq!(
        out.main.as_ref().unwrap().action,
        "left: overlord runs there"
    );
    let booted = BootRestore.restore(&f.swarm).await.unwrap();
    assert!(booted.workspaces[0].get("failed").is_none());
    assert_eq!(booted.workspaces[0]["key"], KEY);
}

#[tokio::test]
async fn a_workspace_whose_recorded_directory_is_gone_is_skipped_and_nothing_is_started() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    let gone = f.world.root().join("gone");
    f.exec(
        "UPDATE workspaces SET cwd=? WHERE key=?",
        rusqlite::params![gone.display().to_string(), KEY],
    );
    let out = restore_workspace(&f.swarm, KEY).await.unwrap();
    assert_eq!(
        out.skipped,
        Some(format!(
            "workspace {KEY}'s directory {} is gone",
            gone.display()
        ))
    );
    assert!(out.sessions.is_none() && out.main.is_none() && out.failed.is_none());
    assert!(f.rpc.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn restore_treats_a_refused_start_as_permanent_leaving_the_row_on_its_old_home() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    let brief = f.file("ann-brief.md");
    f.exec(
        "UPDATE sessions SET brief=?, pane='old', home='old' WHERE workspace=? AND name='Ann'",
        rusqlite::params![brief, KEY],
    );
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Lead");
        rpc.refuse_start = true;
    }
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let w = &out.workspaces[0];
    let ann = &w.sessions.as_ref().unwrap()[0];
    assert_eq!(ann.action, "skipped: Refused: rpc Ann exited as it started");
    assert_eq!(ann.backend_error, Some(false));
    assert!(w.failed.is_none());
    let pane: Option<String> = f
        .swarm
        .db()
        .conn()
        .query_row("SELECT pane FROM sessions WHERE name='Ann'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(pane.as_deref(), Some("old"));
}

#[tokio::test]
async fn restore_moves_an_orchestrator_into_its_new_home() {
    let f = Fixture::new(|_| {});
    let brief = f.file("orc-brief.md");
    f.exec(
        "INSERT INTO sessions (profile, workspace, name, pane, home, brief, created_ts) VALUES ('orchestrator', ?, 'Orc', 'old-orc', 'old-orc', ?, ?)",
        rusqlite::params![KEY, brief, T0],
    );
    f.rpc.lock().unwrap().child("Lead");
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let w = &out.workspaces[0];
    assert!(w.sessions.as_ref().unwrap().is_empty());
    let row = |sql: &str| -> (String, String, Option<String>) {
        f.swarm
            .db()
            .conn()
            .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
    };
    assert_eq!(
        row("SELECT pane, home, NULL FROM sessions WHERE profile='orchestrator' AND name='Orc'"),
        ("Orc".to_owned(), "Orc".to_owned(), None)
    );
}

#[test]
fn adopting_a_home_refuses_a_name_that_holds_no_such_role() {
    let f = Fixture::new(|_| {});
    for (profile, name, why) in [
        (
            AdoptProfile::Main,
            "Ann",
            "Ann is not the main session of /test/workspace (Lead is)",
        ),
        (
            AdoptProfile::Special(Profile::Orchestrator),
            "Tia",
            "Tia is not the orchestrator of /test/workspace",
        ),
    ] {
        let target = AdoptTarget {
            profile,
            name: name.to_owned(),
            pane: "p".to_owned(),
            home: "h".to_owned(),
        };
        let e = adopt_pane(&f.swarm, KEY, &target).unwrap_err();
        assert_eq!(e.message(), why);
    }
}

#[tokio::test]
async fn the_seed_file_fills_empty_sessions_only_and_is_retired() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
    });
    f.exec(
        "UPDATE sessions SET session_file='/kept' WHERE name='Bob'",
        [],
    );
    let seed = f.state().join(SEED_FILE);
    std::fs::write(
        &seed,
        json!({
            "sessions": {"Ann": "/a.jsonl", "Bob": "/b.jsonl", "Zed": 3},
            "main": {KEY: "/lead.jsonl", "/nope": "/x"},
            "agents": {"Ann": "/old.jsonl"},
            "leads": {KEY: "/old.jsonl"},
        })
        .to_string(),
    )
    .unwrap();
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ann");
        rpc.child("Bob");
        rpc.child("Lead");
    }
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let seeded = serde_json::to_value(out.seed.unwrap()).unwrap();
    assert_eq!(
        seeded["imported"],
        json!([
            {"kind": "session", "workspace": KEY, "name": "Ann", "session": "/a.jsonl"},
            {"kind": "main", "workspace": KEY, "name": "Lead", "session": "/lead.jsonl"},
        ])
    );
    assert_eq!(
        seeded["ignored"],
        json!([
            {"kind": "session", "name": "Bob", "why": "no empty row of that name"},
            {"kind": "session", "name": "Zed", "why": "not a session path: 3"},
            {"kind": "main", "name": "/nope", "why": "no such workspace with an empty session"},
        ])
    );
    assert_eq!(seeded["retired"], json!(format!("{}.done", seed.display())));
    assert!(!seed.exists());
    let db = f.swarm.db();
    assert_eq!(
        session_file_of(&db, KEY, "Bob").unwrap().as_deref(),
        Some("/kept")
    );
    assert_eq!(
        session_file_of(&db, KEY, "Lead").unwrap().as_deref(),
        Some("/lead.jsonl")
    );
}

#[tokio::test]
async fn an_old_shaped_seed_imports_nothing_and_is_retired() {
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    let seed = f.state().join(SEED_FILE);
    std::fs::write(
        &seed,
        json!({"agents": {"Ann": "/a.jsonl"}, "leads": {KEY: "/lead.jsonl"}}).to_string(),
    )
    .unwrap();
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ann");
        rpc.child("Lead");
    }
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let seeded = out.seed.unwrap();
    assert!(seeded.imported.is_empty() && seeded.ignored.is_empty());
    assert_eq!(seeded.retired, json!(format!("{}.done", seed.display())));
    assert_eq!(session_file_of(&f.swarm.db(), KEY, "Ann").unwrap(), None);
}

#[tokio::test]
async fn an_unreadable_seed_is_reported_and_left_in_place() {
    let f = Fixture::new(|_| {});
    let seed = f.state().join(SEED_FILE);
    std::fs::write(&seed, "not json").unwrap();
    f.rpc.lock().unwrap().child("Lead");
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let seeded = out.seed.unwrap();
    assert_eq!(seeded.retired, json!(false));
    assert!(seeded.ignored[0].why.is_some());
    assert!(seed.exists());
}

#[tokio::test]
async fn the_seed_report_quotes_a_non_path_as_js_string_prints_it() {
    let f = Fixture::new(|_| {});
    let seed = f.state().join(SEED_FILE);
    std::fs::write(
        &seed,
        json!({"sessions": {"Ed": "", "Fay": ["/a", null, 2], "Gus": {"x": 1}}}).to_string(),
    )
    .unwrap();
    f.rpc.lock().unwrap().child("Lead");
    let out = restore(&f.swarm, Duration::ZERO).await.unwrap();
    let seeded = serde_json::to_value(out.seed.unwrap()).unwrap();
    assert_eq!(
        seeded["ignored"],
        json!([
            {"kind": "session", "name": "Ed", "why": "not a session path: ''"},
            {"kind": "session", "name": "Fay", "why": "not a session path: /a,,2"},
            {"kind": "session", "name": "Gus", "why": "not a session path: [object Object]"},
        ])
    );
}

#[tokio::test]
async fn a_db_failure_reading_a_mains_row_keeps_the_seed_for_the_next_restore() {
    let f = Fixture::new(|_| {});
    let seed = f.state().join(SEED_FILE);
    std::fs::write(&seed, json!({"main": {KEY: "/lead.jsonl"}}).to_string()).unwrap();
    // The main session's read no longer prepares: a real db failure, not an absent row.
    f.exec(
        "ALTER TABLE sessions RENAME COLUMN session_file TO session_file_gone",
        [],
    );
    let e = restore(&f.swarm, Duration::ZERO).await.unwrap_err();
    assert!(e.message().contains("session_file"), "{}", e.message());
    assert!(seed.exists());
}

// ---- aside ----

#[test]
fn the_line_the_main_parses() {
    assert_eq!(
        aside_line("delete", "s1", "Title"),
        "[panel] delete s1: Title"
    );
}

fn asked<'a>(slug: &'a str, action: &'a str, text: Option<&'a str>) -> AsideRequest<'a> {
    AsideRequest {
        key: KEY,
        slug,
        action,
        text,
    }
}

#[tokio::test]
async fn close_tells_the_main_the_exact_line_from_user() {
    let f = Fixture::new(|db| ticket(db, "s1", None));
    let rpc = FakeBackend::default();
    let out = aside(
        &f.swarm.db,
        &rpc,
        f.told.as_ref(),
        &asked("s1", "close", None),
    )
    .await
    .unwrap();
    assert_eq!(out.line.as_deref(), Some("[panel] close s1: Title"));
    assert_eq!(out.to, "Lead");
    assert_eq!(
        f.told.sent(),
        [(
            "Lead".to_owned(),
            "[panel] close s1: Title\nfrom the user".to_owned()
        )]
    );
    let e = aside(
        &f.swarm.db,
        &rpc,
        f.told.as_ref(),
        &asked("s1", "pause", Some("x")),
    )
    .await
    .unwrap_err();
    assert_eq!(
        e.message(),
        "--text is steer's alone; pause sends a fixed text"
    );
    assert!(rpc.calls().is_empty());
}

#[tokio::test]
async fn rename_tells_the_tickets_session_from_user() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        ticket(db, "s1", Some("Ann"));
    });
    let rpc = FakeBackend::default();
    let out = aside(
        &f.swarm.db,
        &rpc,
        f.told.as_ref(),
        &asked("s1", "rename", None),
    )
    .await
    .unwrap();
    assert_eq!((out.to.as_str(), out.line), ("Ann", None));
    let sent = f.told.sent();
    assert_eq!(sent[0].0, "Ann");
    assert!(
        sent[0].1.starts_with(
            "[s1] rename your ticket\nfrom the user\n\n**Rename from the user, via the panel:**"
        ),
        "{}",
        sent[0].1
    );
}

#[tokio::test]
async fn steer_goes_into_the_session_as_a_steer_and_refuses_no_session_or_no_text() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        ticket(db, "s1", Some("Ann"));
        ticket(db, "s2", None);
    });
    let rpc = FakeBackend::default();
    let out = aside(
        &f.swarm.db,
        &rpc,
        f.told.as_ref(),
        &asked("s1", "steer", Some(" go left ")),
    )
    .await
    .unwrap();
    assert_eq!(out.to, "Ann");
    assert_eq!(
        rpc.calls(),
        [json!([
            "steer",
            "Ann",
            "**Steer from the user, via the panel:**\n\ngo left",
            []
        ])]
    );
    assert!(f.told.sent().is_empty());
    for (slug, text, why) in [
        ("s2", Some("x"), "'s2' has no session to steer"),
        (
            "s1",
            Some("  "),
            "steer needs --text: what to tell the session",
        ),
    ] {
        let e = aside(
            &f.swarm.db,
            &rpc,
            f.told.as_ref(),
            &asked(slug, "steer", text),
        )
        .await
        .unwrap_err();
        assert_eq!(e.message(), why);
    }
}

// ---- reassign ----

mod fifo_reassign;

fn no_stop(_: u32) -> Result<(), Error> {
    Ok(())
}

#[tokio::test]
async fn reassign_refuses_before_any_kill() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        session(db, "Old", None);
        ticket(db, "s1", Some("Ann"));
        ticket(db, "free", None);
    });
    f.exec("UPDATE sessions SET retired_ts=1 WHERE name='Old'", []);
    for (slug, to, why) in [
        (
            "free",
            "Bob",
            "subject free has no session to take it from: use `overlord subject assign`",
        ),
        ("s1", "Ann", "Ann already holds s1"),
        ("s1", "Old", "Old is retired"),
    ] {
        let e = reassign_ticket(
            &f.swarm,
            KEY,
            slug,
            ReassignTo {
                session: to,
                reason: None,
            },
            Duration::from_secs(1),
            &no_stop,
        )
        .await
        .unwrap_err();
        assert_eq!(e.message(), why);
    }
    assert!(f.rpc.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn reassign_moves_an_idle_holders_ticket_and_stores_the_new_sessions_start_prompt() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        ticket(db, "s1", Some("Ann"));
    });
    let out = reassign_ticket(
        &f.swarm,
        KEY,
        "s1",
        ReassignTo {
            session: "Bob",
            reason: Some("stuck"),
        },
        Duration::from_secs(1),
        &no_stop,
    )
    .await
    .unwrap();
    assert_eq!(out["from"], json!("Ann"));
    assert_eq!(out["to"], json!("Bob"));
    assert_eq!(out["stopped"], Value::Null);
    let prompt = pending(&f.swarm.db(), KEY, "s1").unwrap().unwrap();
    assert!(
        prompt.starts_with(&start_prompt(
            "s1",
            "Title",
            "Reassigned to you: `s1`: Title. It was taken from Ann (stuck), whose session was stopped."
        )),
        "{prompt}"
    );
    assert!(prompt.contains("every stop leaves one record"), "{prompt}");
    let marked: i64 = f
        .swarm
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM starting_tickets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(marked, 0, "the session is no longer marked starting");
}

/// A stop that ends the child as SIGTERM would: the fake supervisor drops it.
fn killing(rpc: Arc<Mutex<FakeRpc>>) -> impl Fn(u32) -> Result<(), Error> + Send + Sync {
    move |pid| rpc.lock().unwrap().kill(pid).map_err(Error::refused)
}

fn reassign_fixture() -> Fixture {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        ticket(db, "s1", Some("Ann"));
    });
    f.rpc.lock().unwrap().child("Ann");
    f
}

fn holder(f: &Fixture) -> Option<String> {
    f.swarm
        .db()
        .conn()
        .query_row("SELECT session FROM subjects WHERE slug='s1'", [], |r| {
            r.get(0)
        })
        .unwrap()
}

#[tokio::test]
async fn reassign_refuses_to_stop_an_agent_whose_holder_is_no_longer_a_session() {
    let f = reassign_fixture();
    f.exec("UPDATE sessions SET retired_ts=1 WHERE name='Ann'", []);
    let stopped = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&stopped);
    let stop = move |pid| {
        seen.lock().unwrap().push(pid);
        Ok(())
    };
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let e = reassign_ticket(&f.swarm, KEY, "s1", to, Duration::ZERO, &stop)
        .await
        .unwrap_err();
    assert_eq!(
        e.message(),
        "Ann is not a session of /test/workspace: its agent is not Ann's; nothing stopped or moved"
    );
    assert!(stopped.lock().unwrap().is_empty());
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
}

#[tokio::test]
async fn reassign_stops_the_exact_local_child_and_reports_its_pid() {
    let f = reassign_fixture();
    let pid = f.rpc.lock().unwrap().sessions["Ann"].pid;
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let no_pid_fallback = |_| panic!("local stop must not signal a raw PID");
    let out = reassign_ticket(
        &f.swarm,
        KEY,
        "s1",
        to,
        Duration::from_secs(1),
        &no_pid_fallback,
    )
    .await
    .unwrap();
    assert_eq!(out["stopped"], json!(pid));
    assert!(f.rpc.lock().unwrap().calls.contains(&"kill Ann".to_owned()));
    assert_eq!(holder(&f).as_deref(), Some("Bob"));
}

#[tokio::test]
async fn reassign_local_unknown_does_not_move_the_ticket_even_if_the_child_exits_later() {
    let f = reassign_fixture();
    let pid = {
        let mut rpc = f.rpc.lock().unwrap();
        let pid = rpc.sessions["Ann"].pid;
        rpc.reassign_term_error = Some(Error::Unanswered(format!(
            "no confirmed exit of child pid {pid} after SIGTERM"
        )));
        pid
    };
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let no_pid_fallback = |_| panic!("local stop must not signal a raw PID");
    let e = reassign_ticket(
        &f.swarm,
        KEY,
        "s1",
        to,
        Duration::from_secs(1),
        &no_pid_fallback,
    )
    .await
    .unwrap_err();
    assert!(matches!(e, Error::Unanswered(why) if why.contains("s1 not moved")));
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
    {
        let mut rpc = f.rpc.lock().unwrap();
        assert_eq!(rpc.calls, ["term Ann"]);
        rpc.kill(pid).unwrap();
    }
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
}

#[tokio::test]
async fn reassign_local_refusal_does_not_retry_move_or_queue_a_start() {
    let f = reassign_fixture();
    let error = Error::refused("SIGTERM was not sent to the selected child");
    f.rpc.lock().unwrap().reassign_term_error = Some(error.clone());
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let no_pid_fallback = |_| panic!("local stop must not signal a raw PID");
    assert_eq!(
        reassign_ticket(
            &f.swarm,
            KEY,
            "s1",
            to,
            Duration::from_secs(1),
            &no_pid_fallback
        )
        .await,
        Err(error)
    );
    assert_eq!(f.rpc.lock().unwrap().calls, ["term Ann"]);
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
    assert!(pending(&f.swarm.db(), KEY, "s1").unwrap().is_none());
}

#[tokio::test]
async fn reassign_remote_child_gone_at_status_does_not_signal_its_old_pid() {
    let f = reassign_fixture();
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.placed.insert("Ann".to_owned());
        rpc.on_status = Some(("Ann", |rpc, name| {
            rpc.sessions.get_mut(name).unwrap().running = false;
        }));
    }
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let no_pid_fallback = |_| panic!("an idle remote holder has no PID to signal");
    let out = reassign_ticket(
        &f.swarm,
        KEY,
        "s1",
        to,
        Duration::from_secs(1),
        &no_pid_fallback,
    )
    .await
    .unwrap();
    assert_eq!(out["stopped"], Value::Null);
    assert_eq!(holder(&f).as_deref(), Some("Bob"));
}

#[tokio::test]
async fn reassign_remote_reads_the_pid_after_status_and_uses_the_legacy_stop_adapter() {
    let f = reassign_fixture();
    let old_pid = {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.placed.insert("Ann".to_owned());
        rpc.on_status = Some(("Ann", |rpc, name| {
            rpc.child(name);
        }));
        rpc.sessions["Ann"].pid
    };
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let stop = killing(Arc::clone(&f.rpc));
    let out = reassign_ticket(&f.swarm, KEY, "s1", to, Duration::ZERO, &stop)
        .await
        .unwrap();
    assert_ne!(out["stopped"], json!(old_pid));
    assert_eq!(f.rpc.lock().unwrap().calls, ["kill Ann"]);
    assert_eq!(holder(&f).as_deref(), Some("Bob"));
}

#[tokio::test]
async fn reassign_an_unproved_route_never_falls_through_to_stop_or_move() {
    for placed in [false, true] {
        let f = reassign_fixture();
        {
            let mut rpc = f.rpc.lock().unwrap();
            if placed {
                rpc.placed.insert("Ann".to_owned());
            }
            rpc.on_status = Some(("Ann", |rpc, name| {
                if !rpc.placed.remove(name) {
                    rpc.sessions.remove(name);
                }
            }));
        }
        let to = ReassignTo {
            session: "Bob",
            reason: None,
        };
        let no_pid_fallback = |_| panic!("unproved route must not signal a raw PID");
        let e = reassign_ticket(&f.swarm, KEY, "s1", to, Duration::ZERO, &no_pid_fallback)
            .await
            .unwrap_err();
        let why = if placed {
            "the holder is no longer remote"
        } else {
            "the selected local child is no longer available"
        };
        assert!(matches!(e, Error::Refused { .. }) && e.message().contains(why));
        assert!(f.rpc.lock().unwrap().calls.is_empty());
        assert_eq!(holder(&f).as_deref(), Some("Ann"));
    }
}

#[tokio::test]
async fn reassign_refuses_when_the_remote_holders_agent_outlives_the_timeout() {
    let f = reassign_fixture();
    let pid = {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.placed.insert("Ann".to_owned());
        rpc.sessions["Ann"].pid
    };
    let to = ReassignTo {
        session: "Bob",
        reason: None,
    };
    let e = reassign_ticket(&f.swarm, KEY, "s1", to, Duration::ZERO, &no_stop)
        .await
        .unwrap_err();
    assert_eq!(
        e.message(),
        format!(
            "Ann's agent pid {pid} in Ann did not exit within 0s after SIGTERM; s1 not moved, and it may still be running"
        )
    );
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
}

// ---- the CLI ----

/// `overlord <args>` as the user in `world`: its exit code and stdout as JSON.
fn cli(world: &World, args: &[&str]) -> (i32, Value) {
    let ran = verb_support::Cli::new(world)
        .args(args)
        .env_remove("OVERLORD_SESSION")
        .run();
    let json = serde_json::from_str(&ran.stdout)
        .unwrap_or_else(|e| panic!("{e}: {} / {}", ran.stdout, ran.stderr));
    (ran.code, json)
}

#[test]
fn subject_assign_and_aside_run_through_the_client() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    {
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        session(&db, "Ann", None);
        ticket(&db, "s1", None);
    }
    let (code, out) = cli(
        &world,
        &[
            "subject",
            "assign",
            "--project",
            KEY,
            "--slug",
            "s1",
            "--session",
            "Ann",
        ],
    );
    assert_eq!(code, 0, "{out}");
    assert_eq!(out["session"], json!("Ann"));
    let (code, out) = cli(
        &world,
        &[
            "subject",
            "aside",
            "--project",
            KEY,
            "--slug",
            "s1",
            "--action",
            "close",
            "--text",
            "x",
        ],
    );
    assert_eq!(code, 1);
    assert_eq!(
        out["error"],
        json!("--text is steer's alone; close sends a fixed text")
    );
}

#[tokio::test]
async fn subject_reassign_is_the_mains_or_the_users_and_moves_the_ticket_through_the_client() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    // A session host that runs nobody: Ann's name is unproven, and her ticket has no agent to stop.
    let _host = verb_support::host(
        &world.state_dir(),
        Arc::new(FakeHost::of(Arc::new(Mutex::new(FakeRpc::new())))),
    );
    let db = Arc::new(Mutex::new(
        Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap(),
    ));
    {
        let db = db.lock().unwrap();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                model: Some("m1"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        session(&db, "Ann", None);
        session(&db, "Bob", None);
        ticket(&db, "s1", Some("Ann"));
    }
    drop(db);
    let reassign = [
        "subject",
        "reassign",
        "--project",
        KEY,
        "--slug",
        "s1",
        "--to",
        "Bob",
        "--reason",
        "stuck",
    ];
    let ran = verb_support::Cli::new(&world)
        .args(reassign)
        .env("OVERLORD_SESSION", "Ann")
        .run();
    assert_eq!(ran.code, 1);
    let refused: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(
        refused["error"],
        json!(
            "only Lead, this workspace's main session, runs `overlord subject reassign` (you are Ann): message it (`write` to its `agent://<pid>`)"
        )
    );
    let (code, out) = cli(&world, &reassign);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        (&out["from"], &out["to"], &out["stopped"]),
        (&json!("Ann"), &json!("Bob"), &Value::Null)
    );
    let (code, again) = cli(&world, &reassign);
    assert_eq!((code, &again["error"]), (1, &json!("Bob already holds s1")));
}

#[tokio::test]
async fn the_daemons_snapshot_pass_records_the_files_and_logs_each_change_once() {
    use crate::daemon::boot::Pass;
    use crate::swarm::snapshot::SnapshotPass;
    let f = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Lead");
        rpc.child("Ann");
    }
    let (_guard, logs) = crate::tests::log_support::capture();
    let mut pass = SnapshotPass;
    pass.run(&f.swarm).await.unwrap();
    assert_eq!(
        session_file_of(&f.swarm.db(), KEY, "Ann")
            .unwrap()
            .as_deref(),
        Some("/s/Ann.jsonl")
    );
    let first = logs.text();
    assert!(first.contains("/s/Ann.jsonl"), "{first}");
    pass.run(&f.swarm).await.unwrap();
    assert_eq!(logs.text(), first, "nothing changed, nothing logged");
}
