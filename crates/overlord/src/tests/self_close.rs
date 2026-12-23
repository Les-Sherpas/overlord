//! A ticket that closes itself (`swarm::self_close`), through the close hooks (which retire its session), only while
//! `subjects.auto-close` is on ([`Fx::new`] turns it on; [`Fx::off`] keeps the default, off, where nothing closes):
//! - a ticket whose every pull request merged, whose session is settled and that has no open ask, task link or card
//!   (`idleness::autoclose`);
//! - a documentalist's ticket, which has no pull request, once its session was idle
//!   `tickets.documentalist_close_after_idle` minutes.
//!
//! A merged ticket with a card or link open, a pull request still open, or a session still working stays open; so does
//! one whose hold was cleared by hand after its idle session's last activity, until that session takes a turn.
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::Told;

use std::collections::BTreeMap;
use std::fs::FileTimes;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tokio::sync::oneshot;

use crate::config::stored::{AUTO_CLOSE_SETTING, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING};
use crate::cron::index::SetEnabled;
use crate::idleness::records::{Clearer, clear_entry};
use crate::idleness::wake::{self, Claim};
use crate::notice::Notify;
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, PROGRAM, SessionHost, SessionPane};
use crate::store::sessions::{NewSession, add_session, add_worker, read_session};
use crate::store::stored::{forget_value, store_value};
use crate::store::task_deps;
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::hooks::NoHooks;
use crate::swarm::models::CatalogModels;
use crate::swarm::self_close::{
    close_all, close_documentalist, close_pass, documentalist_candidates,
};
use crate::swarm::tickets::TicketHooks;
use overlord_core::state::StateDir;
use overlord_core::{Clock, FakeClock};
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

#[derive(Debug)]
struct StatusGate {
    entered: oneshot::Sender<()>,
    resume: oneshot::Receiver<()>,
}

/// The session host: a self-close asks it one thing, whether a session is settled; `working` flips the answer.
#[derive(Debug, Default)]
struct NoHost {
    working: Arc<AtomicBool>,
    /// The host knows no home of that name: the session is gone.
    gone: Arc<AtomicBool>,
    status_gate: Arc<Mutex<Option<StatusGate>>>,
}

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
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let working = self.working.load(Ordering::SeqCst);
        let gone = self.gone.load(Ordering::SeqCst);
        let gate = self.status_gate.lock().unwrap().take();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.entered.send(()).unwrap();
                gate.resume.await.unwrap();
            }
            if gone {
                return Ok(None);
            }
            Ok(Some(SessionPane {
                pane_id: pane.to_owned(),
                status: Some(if working { "working" } else { "idle" }.to_owned()),
                home_id: Some(pane.to_owned()),
                session: Some(PROGRAM.to_owned()),
                ..SessionPane::default()
            }))
        })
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
    fn switch_model<'a>(&'a self, _: &'a str, _: &'a SessionModel) -> BoxFuture<'a, SessionModel> {
        unused()
    }
    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        unused()
    }
}

struct Fx {
    working: Arc<AtomicBool>,
    gone: Arc<AtomicBool>,
    status_gate: Arc<Mutex<Option<StatusGate>>>,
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
        store_value(&db, KEY, AUTO_CLOSE_SETTING, "on", T0).unwrap();
        let told = Arc::new(Told::default());
        let host = NoHost::default();
        let working = Arc::clone(&host.working);
        let gone = Arc::clone(&host.gone);
        let status_gate = Arc::clone(&host.status_gate);
        let swarm = Swarm {
            db: Arc::new(Mutex::new(db)),
            host: Arc::new(host),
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
            working,
            gone,
            status_gate,
            _world: world,
            told,
            swarm,
        }
    }

    /// The fixture with `subjects.auto-close` at its default, off.
    fn off() -> Fx {
        let fx = Fx::new();
        forget_value(&fx.swarm.db(), KEY, AUTO_CLOSE_SETTING).unwrap();
        fx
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

    fn other_worker(&self) {
        add_worker(
            &self.swarm.db(),
            KEY,
            NewSession {
                name: "Bob",
                ..NewSession::default()
            },
            T0,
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

    async fn close_while_status(&self, now: f64, change: impl FnOnce()) -> Vec<String> {
        let (entered, waiting) = oneshot::channel();
        let (release, resume) = oneshot::channel();
        *self.status_gate.lock().unwrap() = Some(StatusGate { entered, resume });
        let (closed, ()) = tokio::join!(self.close(now), async {
            tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
                .await
                .unwrap()
                .unwrap();
            change();
            release.send(()).unwrap();
        });
        closed
    }

    fn task_link(&self, slug: &str, holder: &str) -> i64 {
        task_deps::declare(
            &self.swarm.db(),
            KEY,
            slug,
            "dependency",
            "needs it",
            holder,
            T0,
        )
        .unwrap()
        .card_id
    }

    fn clear_link(&self, card_id: i64) {
        clear_entry(
            &self.swarm.db(),
            KEY,
            card_id,
            Clearer::User,
            "user",
            "cleared",
            T0,
        )
        .unwrap();
    }

    fn claim(&self, card_id: i64) -> Claim {
        wake::claim(&self.swarm.db(), card_id, self.swarm.clock.as_ref())
            .unwrap()
            .unwrap()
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
async fn a_ticket_whose_pull_requests_all_merged_closes_once_its_session_settled_and_retires_the_session()
 {
    let fx = Fx::new();
    fx.merged("done", "Les-Sherpas/app", 9);
    assert_eq!(fx.close(T0 + 60.0).await, ["done"]);
    assert_eq!(fx.closed(&["done"]), [true]);
    let (why, by): (String, String) = fx
        .swarm
        .db()
        .conn()
        .query_row(
            "SELECT detail, 'x' FROM ticket_history WHERE workspace=? AND slug='done' AND kind='closed'",
            [KEY],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((why.as_str(), by.as_str()), ("every PR merged", "x"));
    assert!(fx.retired("Ann"), "the close hooks ran");
    assert!(fx.told.sent().is_empty());
}

#[tokio::test]
async fn a_merged_ticket_stays_open_while_its_session_works_or_anything_still_records_its_stop() {
    let fx = Fx::new();
    // Its session is still working.
    fx.merged("busy", "Les-Sherpas/app", 9);
    fx.working.store(true, Ordering::SeqCst);
    assert_eq!(fx.close(T0 + 60.0).await, NONE);
    fx.working.store(false, Ordering::SeqCst);
    // A card open on it: a release to wait for.
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
         VALUES (?, 'busy', 'wait', 'pr-merged', 'the release', 'Ann', ?)",
        rusqlite::params![KEY, T0],
    );
    assert_eq!(fx.close(T0 + 3600.0).await, NONE);
    fx.sql(
        "UPDATE blockers SET cleared_ts=?, cleared_by='Lead', outcome='cleared' WHERE workspace=?",
        rusqlite::params![T0 + 4000.0, KEY],
    );
    // A task link, an open ask, or an open blocker card on it.
    fx.ticket("other", "Ann", T0);
    fx.sql(
        "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id) VALUES (?, 'busy', 'other', 'r', 'Ann', ?, 900)",
        rusqlite::params![KEY, T0],
    );
    assert_eq!(fx.close(T0 + 7200.0).await, NONE);
    fx.sql(
        "DELETE FROM task_deps WHERE workspace=?",
        rusqlite::params![KEY],
    );
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts) VALUES (?, 'busy', 'wait', 'outside-pr-merged', 'o/r#9', 'Waits for o/r#9 to merge', 'Ann', ?)",
        rusqlite::params![KEY, T0 + 10.0],
    );
    assert_eq!(fx.close(T0 + 7200.0).await, NONE);
    assert_eq!(fx.closed(&["busy"]), [false]);
    assert!(!fx.retired("Ann"));
    // Nothing left: it closes.
    fx.sql(
        "DELETE FROM blockers WHERE workspace=?",
        rusqlite::params![KEY],
    );
    assert_eq!(fx.close(T0 + 7300.0).await, ["busy"]);
}

/// The 2026-12-20 case: every pull request merged and the main session cleared by hand the ticket's only wait card. The
/// idle holder has not taken a turn since, so it never saw its hold go: the ticket stays open until its activity moves
/// past the clear, then closes as before.
#[tokio::test]
async fn a_merged_ticket_whose_last_hold_was_cleared_by_hand_waits_for_its_sessions_next_turn() {
    let fx = Fx::new();
    fx.merged("held", "Les-Sherpas/app", 922);
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 50.0, KEY],
    );
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts, cleared_ts, cleared_by, outcome)
         VALUES (?, 'held', 'wait', 'probe', 'credentials', 'Ann', ?, ?, 'Lead', 'cleared: stale probe')",
        rusqlite::params![KEY, T0, T0 + 100.0],
    );
    assert_eq!(fx.close(T0 + 130.0).await, NONE);
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 100.0, KEY],
    );
    assert_eq!(
        fx.close(T0 + 160.0).await,
        NONE,
        "activity no later than the clear is not a turn after it"
    );
    assert_eq!(fx.closed(&["held"]), [false]);
    assert!(!fx.retired("Ann"));
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 200.0, KEY],
    );
    assert_eq!(fx.close(T0 + 260.0).await, ["held"]);
}

#[tokio::test]
async fn merged_and_documentalist_tickets_require_explicit_close_after_main_handoff() {
    use crate::lenses::questions::{Question, QuestionKind};
    use crate::store::asks::{
        AskState, HandoffWake, claim_user_answer, finish_handoff_dispatch, handoff_answer_sent,
        raise_handoff_question,
    };

    let fx = Fx::new();
    fx.merged("held", "Les-Sherpas/app", 924);
    fx.documentalist();
    fx.ticket("research", "Doc", T0 - DOCUMENTALIST_IDLE);
    let mut q = Question {
        id: "handoff".to_owned(),
        title: "Did the synthetic check pass?".to_owned(),
        context: Vec::new(),
        recommendation: None,
        kind: QuestionKind::Done {
            command: "Report the synthetic result".to_owned(),
        },
    };
    let held = raise_handoff_question(&fx.swarm.db(), KEY, "Lead", &q, None, "held", T0).unwrap();
    q.id = "research-result".to_owned();
    let research =
        raise_handoff_question(&fx.swarm.db(), KEY, "Lead", &q, None, "research", T0).unwrap();
    assert_eq!(fx.close(T0 + 5.0).await, NONE);
    for id in [held, research] {
        let ask = crate::store::asks::ask_of(&fx.swarm.db(), id)
            .unwrap()
            .unwrap();
        assert_eq!(
            claim_user_answer(
                &fx.swarm.db(),
                &ask,
                AskState::Answered,
                Some("{}"),
                "user",
                T0 + 10.0
            )
            .unwrap(),
            Some(true)
        );
        assert!(handoff_answer_sent(&fx.swarm.db(), id, T0 + 11.0).unwrap());
    }
    // Doc consumed its wake and finished before the sender received the receipt.
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Doc'",
        rusqlite::params![T0 + 12.0, KEY],
    );
    for id in [held, research] {
        finish_handoff_dispatch(&fx.swarm.db(), id, HandoffWake::Accepted, T0 + 15.0).unwrap();
    }
    // Ann's already-running turn writes after the receipt; its follow-up is still queued.
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 20.0, KEY],
    );
    assert_eq!(fx.close(T0 + 25.0 + DOCUMENTALIST_IDLE).await, NONE);
    for (slug, holder) in [("held", "Ann"), ("research", "Doc")] {
        tickets::close(
            &fx.swarm.db(),
            KEY,
            slug,
            holder,
            "result handled",
            T0 + 30.0 + DOCUMENTALIST_IDLE,
        )
        .unwrap();
    }
    assert_eq!(fx.closed(&["held", "research"]), [true, true]);
}

#[tokio::test]
async fn activity_in_an_existing_turn_during_a_handoff_wake_cannot_autoclose() {
    use crate::lenses::questions::{Question, QuestionKind};
    use crate::store::asks::{
        AskState, HandoffWake, claim_user_answer, finish_handoff_dispatch, handoff_answer_sent,
        raise_handoff_question,
    };

    let fx = Fx::new();
    fx.merged("held", "Les-Sherpas/app", 924);
    let q = Question {
        id: "handoff".to_owned(),
        title: "Did the synthetic check pass?".to_owned(),
        context: Vec::new(),
        recommendation: None,
        kind: QuestionKind::Done {
            command: "Report the synthetic result".to_owned(),
        },
    };
    let id = raise_handoff_question(&fx.swarm.db(), KEY, "Lead", &q, None, "held", T0).unwrap();
    let ask = crate::store::asks::ask_of(&fx.swarm.db(), id)
        .unwrap()
        .unwrap();
    assert_eq!(
        claim_user_answer(
            &fx.swarm.db(),
            &ask,
            AskState::Cancelled,
            None,
            "user",
            T0 + 1.0
        )
        .unwrap(),
        Some(true)
    );
    assert!(handoff_answer_sent(&fx.swarm.db(), id, T0 + 2.0).unwrap());
    // The existing turn wrote while transport was waiting. That turn has now stopped, with the
    // notice queued but its follow-up not yet started.
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 12.0, KEY],
    );
    finish_handoff_dispatch(&fx.swarm.db(), id, HandoffWake::Accepted, T0 + 20.0).unwrap();
    assert_eq!(fx.close(T0 + 21.0).await, NONE);
    fx.sql(
        "UPDATE sessions SET last_activity_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 25.0, KEY],
    );
    assert_eq!(fx.close(T0 + 30.0).await, NONE);
    fx.gone.store(true, Ordering::SeqCst);
    assert_eq!(
        fx.close(T0 + 40.0).await,
        NONE,
        "transport does not prove a gone holder handled it"
    );
}

/// A task link the main session dropped by hand holds the ticket the same way; one its target's close ended does not.
#[tokio::test]
async fn a_task_link_dropped_by_hand_waits_for_the_next_turn_and_one_the_engine_ended_does_not() {
    let fx = Fx::new();
    fx.merged("linked", "Les-Sherpas/app", 9);
    fx.merged("ended", "Les-Sherpas/app", 10);
    fx.ticket("x", "Ann", T0);
    fx.sql(
        "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id, resolved_ts, resolved_by)
         VALUES (?1, 'linked', 'x', 'r', 'Ann', ?2, 900, ?3, 'Lead'),
                (?1, 'ended', 'x', 'r', 'Ann', ?2, 901, ?3, 'done:x')",
        rusqlite::params![KEY, T0, T0 + 100.0],
    );
    assert_eq!(fx.close(T0 + 130.0).await, ["ended"]);
}

/// A card overlord's own engine ended (its condition held) is no hand clear: the merged ticket closes at once.
#[tokio::test]
async fn a_merged_ticket_whose_card_overlord_ended_closes_without_waiting_for_a_turn() {
    let fx = Fx::new();
    fx.merged("held", "Les-Sherpas/app", 9);
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts, cleared_ts, cleared_by, outcome)
         VALUES (?, 'held', 'wait', 'probe', 'credentials', 'Ann', ?, ?, 'overlord', 'held')",
        rusqlite::params![KEY, T0, T0 + 100.0],
    );
    assert_eq!(fx.close(T0 + 130.0).await, ["held"]);
}

#[tokio::test]
async fn a_failed_ordinary_wake_is_visible_before_the_ticket_can_autoclose() {
    use crate::idleness::records::{WaitSettlement, settle_wait};
    use crate::notice::{Notice, OVERLORD};
    use crate::store::blockers::{self, BlockerKind, NewBlocker, WAIT_WAKE_FAILED};

    let mut fx = Fx::new();
    let clock = Arc::new(FakeClock::new(T0));
    fx.swarm.clock = Arc::<FakeClock>::clone(&clock);
    fx.merged("done", "Les-Sherpas/app", 9);
    let id = {
        let db = fx.swarm.db();
        let (id, _) = blockers::raise(
            &db,
            KEY,
            &NewBlocker {
                slug: "done",
                kind: BlockerKind::Wait,
                name: "pr-merged",
                prose: "Waits for the pull request to merge",
                target: None,
                detail: None,
                owner: None,
                raised_by: "Ann",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
        let card = blockers::get(&db, KEY, id).unwrap().unwrap();
        let evaluated = blockers::wait_generation(&db, KEY, "done")
            .unwrap()
            .unwrap();
        let subject = format!("B{id} wait-pr-merged ended: merged");
        let note = Notice {
            tag: "done",
            subject: &subject,
            from: OVERLORD,
            body: "",
        };
        assert!(matches!(
            settle_wait(
                &db,
                KEY,
                &card,
                &evaluated,
                "merged",
                &note,
                clock.as_ref(),
                T0
            )
            .unwrap(),
            WaitSettlement::Cleared
        ));
        id
    };

    let mut pool = wake::DispatchPool::default();
    clock.advance(Duration::from_secs(3601));
    assert_eq!(fx.close(clock.now()).await, NONE);
    pool.tick_and_join(&fx.swarm).await;
    assert_eq!(
        fx.close(clock.now()).await,
        NONE,
        "expiry precedes alert projection"
    );
    clock.advance(Duration::from_hours(8 * 24));
    // Neither a transient missing pane nor retirement ends the exact assignment or releases its wake failure.
    crate::store::sessions::record_pane_read(&fx.swarm.db(), KEY, "Ann", true, clock.now())
        .unwrap();
    fx.sql(
        "UPDATE sessions SET retired_ts=?2 WHERE workspace=?1 AND name='Ann'",
        (KEY, clock.now()),
    );
    pool.tick_and_join(&fx.swarm).await;
    let alert = {
        let db = fx.swarm.db();
        blockers::sync_wait_wake_failures(&db, KEY, clock.now()).unwrap();
        let open = blockers::open_of(&db, KEY, "done").unwrap();
        let [alert] = open.as_slice() else {
            panic!("expected exactly one alert: {open:?}")
        };
        assert_eq!(alert.name, WAIT_WAKE_FAILED);
        assert!(alert.prose.contains(&format!(
            "B{id} ended, but its wake expired before dispatch"
        )));
        alert.id
    };
    assert_eq!(fx.close(clock.now()).await, NONE);
    fx.sql(
        "UPDATE sessions SET retired_ts=NULL WHERE workspace=?1 AND name='Ann'",
        [KEY],
    );
    clear_entry(
        &fx.swarm.db(),
        KEY,
        alert,
        Clearer::User,
        "user",
        "cleared",
        clock.now(),
    )
    .unwrap();
    assert_eq!(fx.close(clock.now()).await, ["done"]);
}

/// An open `overlord-live` card waits for the user's upgrade of overlordd, which may never come within the ticket's life:
/// alone it does not keep a merged ticket open. Beside another open card, the ticket stays open.
#[tokio::test]
async fn a_merged_ticket_whose_only_open_card_is_overlord_live_closes() {
    let fx = Fx::new();
    fx.merged("live", "Les-Sherpas/app", 9);
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
         VALUES (?1, 'live', 'wait', 'overlord-live', 'abc123', 'Waits for abc123 to be live', 'Ann', ?2),
                (?1, 'live', 'wait', 'pr-merged', NULL, 'the release', 'Ann', ?2)",
        rusqlite::params![KEY, T0],
    );
    assert_eq!(fx.close(T0 + 60.0).await, NONE);
    fx.sql(
        "UPDATE blockers SET cleared_ts=?, cleared_by='overlord', outcome='held' WHERE workspace=? AND name='pr-merged'",
        rusqlite::params![T0 + 100.0, KEY],
    );
    assert_eq!(fx.close(T0 + 130.0).await, ["live"]);
}

/// A gone holder takes no turn: a hand clear does not keep its merged ticket open.
#[tokio::test]
async fn a_merged_ticket_whose_last_hold_was_cleared_by_hand_closes_when_its_session_is_gone() {
    let fx = Fx::new();
    fx.merged("left", "Les-Sherpas/app", 9);
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts, cleared_ts, cleared_by, outcome)
         VALUES (?, 'left', 'wait', 'probe', 'credentials', 'Ann', ?, ?, 'Lead', 'cleared: stale')",
        rusqlite::params![KEY, T0, T0 + 100.0],
    );
    fx.gone.store(true, Ordering::SeqCst);
    assert_eq!(fx.close(T0 + 130.0).await, ["left"]);
}

/// A merged ticket whose session is gone (the host knows no such home) has nobody left to settle: it closes.
#[tokio::test]
async fn a_merged_ticket_whose_session_is_gone_closes() {
    let fx = Fx::new();
    fx.merged("left", "Les-Sherpas/app", 9);
    fx.gone.store(true, Ordering::SeqCst);
    assert_eq!(fx.close(T0 + 60.0).await, ["left"]);
}

#[tokio::test]
async fn a_ticket_with_a_pull_request_still_open_or_none_is_never_autoclosed() {
    let fx = Fx::new();
    fx.merged("two", "Les-Sherpas/app", 9);
    fx.sql(
        "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
         VALUES (?, 'two', 'les-sherpas/app', 10, 'open', 'feat/y', 'branch', ?)",
        rusqlite::params![KEY, T0],
    );
    fx.ticket("plain", "Ann", T0);
    assert_eq!(fx.close(T0 + 7200.0).await, NONE);
    assert_eq!(fx.closed(&["two", "plain"]), [false, false]);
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

/// A documentalist ticket that records its stop (its session's open ask, a parked card) stays open, however idle.
#[tokio::test]
async fn a_documentalist_ticket_with_an_open_ask_or_parked_card_stays_open() {
    let fx = Fx::new();
    fx.documentalist();
    fx.ticket("report", "Doc", T0);
    let late = T0 + 2.0 * DOCUMENTALIST_IDLE;
    fx.sql(
        "INSERT INTO asks (session, pid, request, html, created_ts, kind, slug) VALUES ('Doc', 0, 'c1', '<p>q</p>', ?, 'tool', 'report')",
        rusqlite::params![T0],
    );
    assert_eq!(fx.close(late).await, NONE);
    fx.sql(
        "UPDATE asks SET state='gone' WHERE session=?",
        rusqlite::params!["Doc"],
    );
    fx.sql(
        "INSERT INTO blockers (workspace, slug, kind, name, prose, owner, raised_by, raised_ts)
         VALUES (?, 'report', 'parked', 'parked', 'the user reads it', 'user', 'Doc', ?)",
        rusqlite::params![KEY, T0],
    );
    assert_eq!(fx.close(late).await, NONE);
    fx.sql(
        "UPDATE blockers SET cleared_ts=? WHERE workspace=?",
        rusqlite::params![T0 + 1.0, KEY],
    );
    assert_eq!(fx.close(late).await, ["report"]);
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
    assert_eq!(state["progress"], 1.0);
    assert_eq!(state["summary"], "PR #9 merged in #30; closed by Lead.");
}

#[derive(Debug)]
struct AckGate(Mutex<Option<StatusGate>>);

impl Notify for AckGate {
    fn notify<'a>(&'a self, session: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        assert_eq!(session, "Ann");
        let gate = self.0.lock().unwrap().take().unwrap();
        Box::pin(async move {
            gate.entered.send(()).unwrap();
            gate.resume.await.unwrap();
            Ok(())
        })
    }
}

#[derive(Clone, Copy)]
enum ReassignAt {
    BeforeReceipt,
    AfterReceipt,
    Never,
}

/// Keep a started ticket's idle pane observable across assignment changes. A session file with a known mtime
/// records completed activity before the transport acknowledges the notice.
async fn reconcile_after_manual_wake(
    activity: bool,
    reassign_at: ReassignAt,
    managed_probe: bool,
) -> Vec<String> {
    let mut fx = Fx::new();
    let clock = FakeClock::new(T0);
    fx.swarm.clock = Arc::new(clock.clone());
    fx.other_worker();
    fx.merged("work", "Les-Sherpas/app", 9);
    fx.ticket("dependency", "Bob", T0);
    fx.sql(
        "UPDATE sessions SET pane=name, home=name WHERE workspace=?1 AND name IN ('Ann', 'Bob')",
        [KEY],
    );
    let claim = if managed_probe {
        use crate::idleness::records::{Clearer, LinkClear, LinkDispatch, clear_managed_watch};
        use crate::store::blockers::{self, BlockerKind, NewBlocker};

        let db = fx.swarm.db();
        let (id, _) = blockers::raise(
            &db,
            KEY,
            &NewBlocker {
                slug: "work",
                kind: BlockerKind::Parked,
                name: "probe:synthetic-result-reported",
                target: None,
                prose: "Wait for a synthetic result",
                detail: None,
                owner: Some("Lead"),
                raised_by: "Lead",
                next_ts: Some(T0),
                every_s: Some(300.0),
            },
            T0,
        )
        .unwrap();
        let row = blockers::get(&db, KEY, id).unwrap().unwrap();
        clear_managed_watch(
            &db,
            KEY,
            &row,
            Clearer::Session("Lead"),
            LinkClear {
                by: "Lead",
                from: "Lead",
                outcome: Some("cleared"),
                reason: None,
                delivery: LinkDispatch::Cli(Some(&clock)),
                now: T0,
            },
        )
        .unwrap()
        .unwrap()
        .delivery
        .claim
        .unwrap()
    } else {
        let id = fx.task_link("work", "Ann");
        fx.clear_link(id);
        fx.claim(id)
    };
    let (entered, waiting) = oneshot::channel();
    let (release, resume) = oneshot::channel();
    let gate = AckGate(Mutex::new(Some(StatusGate { entered, resume })));
    let turn = tempfile::NamedTempFile::new().unwrap();
    let change_assignment = || {
        for name in ["Bob", "Ann"] {
            tickets::assign(&fx.swarm.db(), KEY, "work", name, T0 + 10.0).unwrap();
        }
    };
    let (accepted, ()) = tokio::join!(wake::deliver(&fx.swarm.db, &clock, &gate, claim), async {
        waiting.await.unwrap();
        clock.advance(Duration::from_secs(10));
        if activity {
            turn.as_file()
                .set_times(
                    FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_800_000_010)),
                )
                .unwrap();
            fx.sql(
                "UPDATE sessions SET session_file=?1 WHERE workspace=?2 AND name='Ann'",
                [turn.path().to_str().unwrap(), KEY],
            );
        }
        if matches!(reassign_at, ReassignAt::BeforeReceipt) {
            change_assignment();
        }
        clock.advance(Duration::from_secs(110));
        release.send(()).unwrap();
    },);
    assert_eq!(accepted.unwrap().as_deref(), Some("Ann"));
    if matches!(reassign_at, ReassignAt::AfterReceipt) {
        change_assignment();
    }
    if managed_probe {
        let db = fx.swarm.db();
        let same_assignment = matches!(reassign_at, ReassignAt::Never);
        let clear = crate::idleness::records::main_watch_clear_since(
            &db,
            KEY,
            "work",
            T0 - 1.0,
            clock.now(),
        )
        .unwrap();
        assert_eq!(
            clear.is_some(),
            same_assignment,
            "a stale clear is not a successor's stop"
        );
        assert_eq!(
            clear.and_then(|c| c.wake_accepted_at).is_some(),
            same_assignment
        );
        assert_eq!(
            tickets::needs_handoff_close(&db, KEY, "work").unwrap(),
            same_assignment
        );
    }
    clock.advance(Duration::from_secs(181));
    let out = crate::swarm::reconcile::reconcile(&fx.swarm, KEY)
        .await
        .unwrap();
    assert!(out.live.iter().any(|slug| slug == "work"));
    if managed_probe {
        fx.sql(
            "UPDATE sessions SET last_activity_ts=?, pane=NULL, home=NULL WHERE workspace=? AND name='Ann'",
            rusqlite::params![T0 - 1.0, KEY],
        );
        let closes = fx.close(T0 + 320.0).await;
        if matches!(reassign_at, ReassignAt::Never) {
            assert!(closes.is_empty());
            tickets::close(
                &fx.swarm.db(),
                KEY,
                "work",
                "Ann",
                "result handled",
                T0 + 321.0,
            )
            .unwrap();
            assert_eq!(fx.closed(&["work"]), [true]);
        } else {
            assert_eq!(
                closes,
                ["work"],
                "a prior assignment cannot prevent the successor's ordinary autoclose"
            );
        }
    }
    out.opened
}

#[tokio::test]
async fn manual_link_wake_watchdog_compares_activity_to_dispatch_not_delayed_ack() {
    assert_eq!(
        reconcile_after_manual_wake(true, ReassignAt::Never, false).await,
        NONE
    );
    assert_eq!(
        reconcile_after_manual_wake(false, ReassignAt::Never, false).await,
        ["work:lost-wake"],
    );
}

#[tokio::test]
async fn manual_link_wake_watchdog_ignores_old_assignment_before_and_after_ack() {
    for at in [ReassignAt::BeforeReceipt, ReassignAt::AfterReceipt] {
        assert_eq!(reconcile_after_manual_wake(false, at, false).await, NONE);
    }
}

#[tokio::test]
async fn a_managed_probe_receipt_never_counts_as_the_successor_assignments_wake() {
    for at in [
        ReassignAt::Never,
        ReassignAt::BeforeReceipt,
        ReassignAt::AfterReceipt,
    ] {
        assert_eq!(reconcile_after_manual_wake(false, at, true).await, NONE);
    }
}

#[tokio::test]
async fn the_watchdog_still_observes_automatic_task_link_wakes() {
    let mut fx = Fx::new();
    let clock = FakeClock::new(T0);
    fx.swarm.clock = Arc::new(clock.clone());
    fx.other_worker();
    fx.merged("work", "Les-Sherpas/app", 9);
    fx.ticket("dependency", "Bob", T0);
    fx.sql(
        "UPDATE sessions SET pane=name, home=name WHERE workspace=?1 AND name='Ann'",
        [KEY],
    );
    fx.task_link("work", "Ann");
    {
        let db = fx.swarm.db();
        assert!(task_deps::resolve(&db, KEY, "work", "dependency", "done:dependency", T0).unwrap());
        task_deps::mark_woken(&db, KEY, "work", "dependency", T0).unwrap();
    }
    clock.advance(Duration::from_secs(181));
    let out = crate::swarm::reconcile::reconcile(&fx.swarm, KEY)
        .await
        .unwrap();
    assert_eq!(out.opened, ["work:lost-wake"]);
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
    add_session(
        &fx.swarm.db(),
        KEY,
        NewSession {
            name: "Orch",
            profile: Some(Profile::Orchestrator),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    fx.ticket("work", "Ann", T0);
    for (slug, session) in [("orch", "Orch"), ("lead", "Lead")] {
        // A standing or main session holds no ticket through `add`; a stray row is the worst case the hook meets.
        fx.sql(
            "INSERT INTO subjects (workspace, slug, title, body, session, created_ts) VALUES (?, ?, ?, '', ?, ?)",
            rusqlite::params![KEY, slug, slug, session, T0],
        );
        fx.close_by_hand(slug).await;
    }
    fx.close_by_hand("work").await;
    assert!(fx.retired("Ann"));
    assert!(!fx.retired("Orch") && !fx.retired("Lead"));
}

/// Off (the default): a merged ticket whose session settled stays open and its session alive; so does a documentalist's
/// idle ticket. The merge reaches the session as its task-link notice (`merge::link_notice`), which wakes it to close.
#[tokio::test]
async fn with_auto_close_off_nothing_closes_and_no_session_retires() {
    let fx = Fx::off();
    fx.merged("done", "Les-Sherpas/app", 9);
    fx.documentalist();
    fx.ticket("report", "Doc", T0);
    for now in [T0 + 60.0, T0 + DOCUMENTALIST_IDLE + 3600.0] {
        assert_eq!(fx.close(now).await, NONE);
        assert_eq!(
            close_all(&fx.swarm, now).await.unwrap(),
            Vec::<String>::new()
        );
    }
    assert_eq!(fx.closed(&["done", "report"]), [false, false]);
    assert!(!fx.retired("Ann") && !fx.retired("Doc"));
    assert!(fx.told.sent().is_empty());
    // The session closes it itself; then the close hooks retire it as before.
    fx.close_by_hand("done").await;
    assert!(fx.retired("Ann"));
}

#[tokio::test]
async fn a_worker_holding_another_open_ticket_outlives_the_one_that_closed() {
    let fx = Fx::new();
    fx.ticket("work", "Ann", T0);
    fx.ticket("second", "Ann", T0);
    fx.close_by_hand("work").await;
    assert!(!fx.retired("Ann"));
}

#[tokio::test]
async fn stale_merged_status_cannot_close_a_ticket_reassigned_away_and_back() {
    let fx = Fx::new();
    fx.other_worker();
    fx.merged("done", "Les-Sherpas/app", 9);
    assert_eq!(
        fx.close_while_status(T0 + 2.0, || {
            let db = fx.swarm.db();
            tickets::assign(&db, KEY, "done", "Bob", T0 + 1.0).unwrap();
            tickets::assign(&db, KEY, "done", "Ann", T0 + 2.0).unwrap();
        })
        .await,
        NONE
    );
    assert!(!fx.retired("Ann"));
    assert_eq!(fx.close(T0 + 3.0).await, ["done"]);
}

#[tokio::test]
async fn merged_close_rechecks_config_and_a_wake_created_during_status() {
    let fx = Fx::new();
    fx.other_worker();
    fx.merged("done", "Les-Sherpas/app", 9);
    fx.ticket("dependency", "Bob", T0);
    assert_eq!(
        fx.close_while_status(T0, || {
            forget_value(&fx.swarm.db(), KEY, AUTO_CLOSE_SETTING).unwrap();
        })
        .await,
        NONE
    );
    store_value(&fx.swarm.db(), KEY, AUTO_CLOSE_SETTING, "on", T0).unwrap();

    // A gone host skips the activity gate, but the currently live DB assignment still has a durable wake.
    fx.gone.store(true, Ordering::SeqCst);
    assert_eq!(
        fx.close_while_status(T0, || fx.clear_link(fx.task_link("done", "Ann")))
            .await,
        NONE
    );
    assert_eq!(fx.closed(&["done"]), [false]);
    // Explicit close is not fenced.
    fx.close_by_hand("done").await;
    assert!(fx.retired("Ann"));
}

#[tokio::test]
async fn documentalist_close_rechecks_idle_settings_generation_and_new_holds() {
    let fx = Fx::new();
    fx.documentalist();
    fx.ticket("report", "Doc", T0 - DOCUMENTALIST_IDLE);
    fx.ticket("dependency", "Ann", T0);
    let db = fx.swarm.db();
    let (slug, original) = documentalist_candidates(&db, KEY, T0)
        .unwrap()
        .pop()
        .unwrap();

    forget_value(&db, KEY, AUTO_CLOSE_SETTING).unwrap();
    assert!(
        close_documentalist(&db, KEY, &slug, &original, T0)
            .unwrap()
            .is_none()
    );
    store_value(&db, KEY, AUTO_CLOSE_SETTING, "on", T0).unwrap();
    store_value(&db, KEY, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING, "120", T0).unwrap();
    assert!(
        close_documentalist(&db, KEY, &slug, &original, T0)
            .unwrap()
            .is_none()
    );
    forget_value(&db, KEY, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING).unwrap();

    tickets::assign(&db, KEY, &slug, "Ann", T0).unwrap();
    tickets::assign(&db, KEY, &slug, "Doc", T0).unwrap();
    assert!(
        close_documentalist(&db, KEY, &slug, &original, T0)
            .unwrap()
            .is_none()
    );
    let (_, current) = documentalist_candidates(&db, KEY, T0)
        .unwrap()
        .pop()
        .unwrap();
    drop(db);

    let card = fx.task_link(&slug, "Doc");
    assert!(
        close_documentalist(&fx.swarm.db(), KEY, &slug, &current, T0)
            .unwrap()
            .is_none()
    );
    fx.clear_link(card);
    assert!(
        close_documentalist(&fx.swarm.db(), KEY, &slug, &current, T0)
            .unwrap()
            .is_none()
    );
    assert_eq!(fx.closed(&[&slug]), [false]);
}

#[tokio::test]
async fn documentalist_waits_for_pending_and_claimed_wakes_but_not_for_delivery_results() {
    for accepted in [true, false] {
        let fx = Fx::new();
        fx.documentalist();
        fx.ticket("report", "Doc", T0 - DOCUMENTALIST_IDLE);
        fx.ticket("dependency", "Ann", T0);
        let card = fx.task_link("report", "Doc");
        fx.clear_link(card);
        assert_eq!(fx.close(T0).await, NONE, "pending wake");
        let claim = fx.claim(card);
        assert_eq!(fx.close(T0).await, NONE, "claimed wake");
        if !accepted {
            fx.told.fail_next("transport unavailable");
        }
        let told = wake::deliver(
            &fx.swarm.db,
            fx.swarm.clock.as_ref(),
            fx.told.as_ref(),
            claim,
        )
        .await
        .unwrap();
        assert_eq!(told.as_deref(), accepted.then_some("Doc"));
        assert_eq!(fx.close(T0).await, ["report"]);
    }
}

#[tokio::test]
async fn documentalist_ignores_expired_and_stale_assignment_wakes() {
    for claimed in [None, Some(false), Some(true)] {
        let fx = Fx::new();
        fx.documentalist();
        fx.ticket("report", "Doc", T0 - DOCUMENTALIST_IDLE);
        fx.ticket("dependency", "Ann", T0);
        let card = fx.task_link("report", "Doc");
        fx.clear_link(card);
        let now = match claimed {
            None => {
                let db = fx.swarm.db();
                tickets::assign(&db, KEY, "report", "Ann", T0).unwrap();
                tickets::assign(&db, KEY, "report", "Doc", T0).unwrap();
                T0
            }
            Some(claimed) => {
                let _unsettled_claim = claimed.then(|| fx.claim(card));
                let deadline: f64 = fx
                    .swarm
                    .db()
                    .conn()
                    .query_row(
                        "SELECT deadline FROM task_link_wakes WHERE card_id=?",
                        [card],
                        |row| row.get(0),
                    )
                    .unwrap();
                // Neither pending nor claimed rows need a cleanup pass to stop fencing at their deadlines.
                assert_eq!(fx.close(deadline - 1.0).await, NONE);
                deadline
            }
        };
        assert_eq!(fx.close(now).await, ["report"]);
    }
}
