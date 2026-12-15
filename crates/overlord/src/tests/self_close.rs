//! A ticket that closes itself (`swarm::self_close`): only a documentalist's ticket, which has no pull request, once its
//! session was idle `tickets.documentalist_close_after_idle` minutes, through the close hooks (which retire its session).
//! A worker's ticket never closes because a pull request of it merged, however long its session idles: its session
//! closes it (`subject close`), as the main session may.
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::Told;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::cron::index::SetEnabled;
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, SessionHost, SessionPane};
use crate::store::sessions::{NewSession, add_session, add_worker, read_session};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::hooks::NoHooks;
use crate::swarm::models::CatalogModels;
use crate::swarm::self_close::{close_all, close_pass};
use crate::swarm::tickets::TicketHooks;
use overlord_core::FakeClock;
use overlord_core::state::StateDir;
use overlord_db::testdb;
use overlord_testkit::World;

const KEY: &str = "/r";
const T0: f64 = 1_800_000_000.0;
/// What a pass that closes nothing returns.
const NONE: [&str; 0] = [];
/// `tickets.documentalist_close_after_idle`'s default, in seconds.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of minutes"
)]
const DOCUMENTALIST_IDLE: f64 =
    crate::config::stored::DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES as f64 * 60.0;

/// The session host: a self-close never asks it anything.
#[derive(Debug, Default)]
struct NoHost;

fn unused<'a, T: Send + 'a>() -> BoxFuture<'a, T> {
    Box::pin(async { panic!("the session host is asked nothing before a close") })
}

impl SessionHost for NoHost {
    fn open_home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Home> {
        unused()
    }
    fn start<'a>(&'a self, _: &'a str, _: &'a Launch) -> BoxFuture<'a, ()> {
        unused()
    }
    fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn stop_for_relaunch<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn prompt<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        unused()
    }
    fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        unused()
    }
    fn session_path(&self, _: Option<&SessionPane>) -> Option<String> {
        None
    }
    fn foreground<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        unused()
    }
    fn is_main<'a>(&'a self, _: &'a SessionPane) -> BoxFuture<'a, bool> {
        unused()
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        unused()
    }
    fn switch_model<'a>(&'a self, _: &'a str, _: &'a SessionModel) -> BoxFuture<'a, ()> {
        unused()
    }
    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        unused()
    }
}

struct Fx {
    _world: World,
    told: Arc<Told>,
    swarm: Swarm,
}

impl Fx {
    fn new() -> Fx {
        let world = World::new();
        std::fs::create_dir_all(StateDir::resolve(&world.env).unwrap().path()).unwrap();
        let db = testdb();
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
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "Ann",
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        let told = Arc::new(Told::default());
        let swarm = Swarm {
            db: Arc::new(Mutex::new(db)),
            host: Arc::new(NoHost),
            models: Arc::new(CatalogModels {
                env: world.env.clone(),
            }),
            clock: Arc::new(FakeClock::new(T0)),
            env: world.env.clone(),
            notify: Arc::<Told>::clone(&told),
            random: Arc::new(|| 0.0),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(SetEnabled),
            hooks: Arc::new(NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fx {
            _world: world,
            told,
            swarm,
        }
    }

    fn sql(&self, sql: &str, params: impl rusqlite::Params) {
        self.swarm.db().conn().execute(sql, params).unwrap();
    }

    /// `slug`, held by `session`, opened at `opened`.
    fn ticket(&self, slug: &str, session: &str, opened: f64) {
        tickets::add(
            &self.swarm.db(),
            KEY,
            &NewTicket {
                slug,
                title: slug,
                session: Some(session),
                ..NewTicket::default()
            },
            opened,
        )
        .unwrap();
    }

    /// The documentalist session `Doc`.
    fn documentalist(&self) {
        add_session(
            &self.swarm.db(),
            KEY,
            NewSession {
                name: "Doc",
                profile: Some(Profile::Documentalist),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }

    /// `slug`, Ann's, whose pull request `repo`#`pr` merged under its slot at T0: in its links and on its merge slot
    /// with its `merged` event; nothing else of it open.
    fn merged(&self, slug: &str, repo: &str, pr: i64) {
        self.ticket(slug, "Ann", T0 - 1000.0);
        self.sql(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
             VALUES (?, ?, ?, ?, 'merged', 'feat/x', 'branch', ?)",
            rusqlite::params![KEY, slug, repo.to_lowercase(), pr, T0],
        );
        self.sql(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
             VALUES (?1, (SELECT COALESCE(MAX(slot_no), 0) + 1 FROM merge_slot WHERE workspace=?1),
                     ?2, 'main', ?3, ?4, 'Ann', 'h', 'merged', ?5, ?6)",
            rusqlite::params![KEY, repo, pr, slug, T0 - 900.0, T0],
        );
        self.sql(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
             SELECT workspace, slot_no, ?1, 'merged', 'abc' FROM merge_slot WHERE workspace=?2 AND repo=?3 AND pr=?4",
            rusqlite::params![T0, KEY, repo, pr],
        );
    }

    async fn close(&self, now: f64) -> Vec<String> {
        close_pass(&self.swarm, KEY, now).await.unwrap()
    }

    fn closed(&self, slugs: &[&str]) -> Vec<bool> {
        let db = self.swarm.db();
        slugs
            .iter()
            .map(|s| tickets::get(&db, KEY, s).unwrap().closed.is_some())
            .collect()
    }

    /// Close `slug` as `subject close` does: the close, then every close hook.
    async fn close_by_hand(&self, slug: &str) {
        let closed =
            tickets::close(&self.swarm.db(), KEY, slug, "Lead", "closed by Lead", T0).unwrap();
        self.swarm.tickets.closed(&self.swarm, KEY, &closed).await;
    }

    fn retired(&self, name: &str) -> bool {
        read_session(&self.swarm.db(), KEY, name)
            .unwrap()
            .unwrap()
            .retired_ts
            .is_some()
    }
}

#[tokio::test]
async fn a_ticket_whose_pull_requests_all_merged_stays_open_however_long_its_session_idles() {
    let fx = Fx::new();
    // A release ticket: its last pull request merged, its session waits on the release's CI run.
    fx.merged("release", "Les-Sherpas/oh-my-pi", 24);
    fx.sql(
        "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?, 'release', 'Ann', 'merged', 'o/r#9', ?)",
        rusqlite::params![KEY, T0 + 10.0],
    );
    // A ticket whose one pull request merged and whose session went quiet with nothing declared.
    fx.merged("quiet", "Les-Sherpas/app", 9);
    for later in [300.0, 3600.0, 7.0 * 86_400.0] {
        assert_eq!(
            fx.close(T0 + later).await,
            NONE,
            "{later} s after the merge"
        );
    }
    assert_eq!(fx.closed(&["release", "quiet"]), [false, false]);
    assert!(fx.told.sent().is_empty());
    assert!(!fx.retired("Ann"));
}

#[tokio::test]
async fn a_documentalist_ticket_with_no_pull_request_closes_once_its_session_was_idle_long_enough()
{
    let fx = Fx::new();
    fx.documentalist();
    let opened = T0 - 1000.0;
    fx.ticket("report", "Doc", opened);
    fx.ticket("fix", "Ann", opened);
    // The user's reading time counts: its session's activity moves the wait.
    assert_eq!(fx.close(opened + DOCUMENTALIST_IDLE - 1.0).await, NONE);
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Doc'",
        rusqlite::params![opened + 600.0, KEY],
    );
    assert_eq!(fx.close(opened + DOCUMENTALIST_IDLE).await, NONE);
    assert_eq!(
        fx.close(opened + 600.0 + DOCUMENTALIST_IDLE).await,
        ["report"]
    );
    assert_eq!(
        fx.closed(&["report", "fix"]),
        [true, false],
        "a worker's ticket with no pull request is its holder's or the main session's to close"
    );
    assert!(
        fx.told.sent().is_empty(),
        "the main session is told nothing"
    );
}

#[tokio::test]
async fn a_documentalist_ticket_holding_a_live_merge_slot_stays_open() {
    let fx = Fx::new();
    fx.documentalist();
    fx.ticket("report", "Doc", T0);
    fx.sql(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
         VALUES (?, 1, 'Les-Sherpas/d', 'main', 'report', 'Doc', 'ordered', ?, ?)",
        rusqlite::params![KEY, T0, T0],
    );
    assert_eq!(fx.close(T0 + 2.0 * DOCUMENTALIST_IDLE).await, NONE);
    fx.sql(
        "UPDATE merge_slot SET state='cancelled' WHERE workspace=? AND slot_no=1",
        rusqlite::params![KEY],
    );
    assert_eq!(fx.close(T0 + 2.0 * DOCUMENTALIST_IDLE).await, ["report"]);
}

#[tokio::test]
async fn a_ticket_its_session_closed_after_its_pull_request_merged_in_a_train_reads_merged_in_that_train()
 {
    let fx = Fx::new();
    fx.merged("work", "Les-Sherpas/app", 9);
    fx.sql(
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
         SELECT workspace, slot_no, ?1, 'merged-in-train', 'Les-Sherpas/app#30 m30' FROM merge_slot WHERE workspace=?2",
        rusqlite::params![T0, KEY],
    );
    fx.sql(
        "INSERT INTO watchers (workspace, slug, next_run_ts, state) VALUES (?, 'work', NULL, NULL)",
        rusqlite::params![KEY],
    );
    fx.close_by_hand("work").await;
    let state: String = fx
        .swarm
        .db()
        .conn()
        .query_row(
            "SELECT state FROM watchers WHERE workspace=? AND slug='work'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["current_status"], "merged");
    assert_eq!(state["summary"], "PR #9 merged in #30; closed by Lead.");
}

#[tokio::test]
async fn closes_over_every_workspace() {
    let fx = Fx::new();
    init_workspace(
        &fx.swarm.db(),
        "/other",
        "Lead",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    fx.documentalist();
    fx.ticket("report", "Doc", T0);
    assert_eq!(
        close_all(&fx.swarm, T0 + DOCUMENTALIST_IDLE).await.unwrap(),
        ["/r report"]
    );
}

#[tokio::test]
async fn the_close_retires_the_workers_session_and_only_a_worker_s() {
    let fx = Fx::new();
    for (name, profile, instance) in [
        ("Rev", Profile::Reviewer, Some("r1")),
        ("Orch", Profile::Orchestrator, None),
    ] {
        add_session(
            &fx.swarm.db(),
            KEY,
            NewSession {
                name,
                profile: Some(profile),
                instance,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    fx.ticket("work", "Ann", T0);
    for (slug, session) in [("rev", "Rev"), ("orch", "Orch"), ("lead", "Lead")] {
        // A standing or main session holds no ticket through `add`; a stray row is the worst case the hook meets.
        fx.sql(
            "INSERT INTO subjects (workspace, slug, title, body, session, created_ts) VALUES (?, ?, ?, '', ?, ?)",
            rusqlite::params![KEY, slug, slug, session, T0],
        );
        fx.close_by_hand(slug).await;
    }
    fx.close_by_hand("work").await;
    assert!(fx.retired("Ann"));
    assert!(!fx.retired("Rev") && !fx.retired("Orch") && !fx.retired("Lead"));
}

#[tokio::test]
async fn a_worker_holding_another_open_ticket_outlives_the_one_that_closed() {
    let fx = Fx::new();
    fx.ticket("work", "Ann", T0);
    fx.ticket("second", "Ann", T0);
    fx.close_by_hand("work").await;
    assert!(!fx.retired("Ann"));
}
