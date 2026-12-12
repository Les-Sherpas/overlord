//! A reviewer that holds a review and says nothing: idle on it with no verdict, it is nudged once past
//! `reviewers.idle-held-minutes`, then the request is taken back and handed to another reviewer, and the main session
//! is told once; a verdict in between settles it and neither happens. `reviewer::held` for the idle pass,
//! `supervisor::stagnation` for a reviewer working too long on one review.
#![allow(clippy::assert_is_empty)]

use std::collections::BTreeMap;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::exec::FakeExec;
use overlord_db::{Db, testdb};

use crate::merge::slots::{NewVerdict, Verdict, record_verdict};
use crate::processes::tree::{ProcessTrees, TreeReading};
use crate::reviewer::held::watch_held;
use crate::reviewer::pool::{PoolMemory, PoolOps};
use crate::reviewer::requests::{
    Ask, MergeAsk, RequestState, SilentTakeBack, assign, held_by, mark_nudged, open_requests,
    request_merge, take_back_silent,
};
use crate::rpc::backend::BoxFuture;
use crate::session_host::{PROGRAM, SessionPane};
use crate::store::sessions::{NewSession, Session, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add as add_ticket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::supervisor::stagnation::{StagnationDeps, check};
use crate::supervisor::tickets::{LiveState, Observed};
use crate::tests::notice_support::{Told, body, head};
use crate::tests::slot_support::{ReadySlot, ready_slot};

const KEY: &str = "/test/held";
const REPO: &str = "Les-Sherpas/overlord";
const T0: f64 = 1_800_000_000.0;
const MIN: f64 = 60.0;
const WINDOW: f64 = 3.0 * MIN;

/// The session host: one home per reviewer, its status what the test set.
#[derive(Debug, Default)]
struct Panes {
    status: Mutex<BTreeMap<String, String>>,
    /// The session host answers every status read with an error.
    down: Mutex<bool>,
}

impl Panes {
    fn forget(&self, name: &str) {
        self.status.lock().unwrap().remove(&format!("p{name}"));
    }

    fn set(&self, name: &str, status: &str) {
        self.status
            .lock()
            .unwrap()
            .insert(format!("p{name}"), status.to_owned());
    }

    fn get(&self, pane: &str) -> Option<SessionPane> {
        self.status
            .lock()
            .unwrap()
            .get(pane)
            .map(|status| SessionPane {
                pane_id: pane.to_owned(),
                session: Some(PROGRAM.to_owned()),
                env_session: None,
                status: Some(status.clone()),
                home_id: None,
                cwd: None,
                node: None,
                failed: None,
            })
    }
}

struct Fx {
    db: Mutex<Db>,
    panes: Panes,
    told: Told,
}

impl PoolOps for Fx {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        Box::pin(async move {
            if *self.panes.down.lock().unwrap() {
                return Err(Error::Unavailable(
                    "the session host did not answer".to_owned(),
                ));
            }
            Ok(self.panes.get(pane))
        })
    }

    fn spawn<'a>(
        &'a self,
        _key: &'a str,
        _slot: &'a str,
        _model: Option<&'a str>,
    ) -> BoxFuture<'a, String> {
        Box::pin(async { Err(Error::refused("no spawning in this test")) })
    }

    fn retire<'a>(&'a self, _key: &'a str, _reviewer: &'a Session) -> BoxFuture<'a, ()> {
        Box::pin(async { Err(Error::refused("no retiring in this test")) })
    }

    fn relaunch<'a>(&'a self, _key: &'a str, _name: &'a str, _model: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async { Err(Error::refused("no relaunching in this test")) })
    }
}

impl Fx {
    /// Main session `Lead`, reviewers `Sam` and `Rex` idle, and PR 1 of `s1` requested: assigned to `Sam`.
    fn new() -> Fx {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0 - 3_600.0,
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
            T0 - 3_600.0,
        )
        .unwrap();
        for (name, slot) in [("Sam", "1"), ("Rex", "2")] {
            db.conn()
                .execute(
                    "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts)
                     VALUES ('reviewer', ?, ?, ?, ?, ?, ?)",
                    rusqlite::params![KEY, slot, name, format!("p{name}"), T0 - 300.0, T0 - 300.0],
                )
                .unwrap();
        }
        add_ticket(
            &db,
            KEY,
            &NewTicket {
                slug: "s1",
                title: "s1",
                body: "",
                session: Some("Ann"),
                ..NewTicket::default()
            },
            T0,
        )
        .unwrap();
        ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 1,
                slug: "s1",
                session: "Ann",
                head: "h1",
            },
            T0,
        );
        request_merge(
            &db,
            KEY,
            MergeAsk {
                slug: "s1",
                repo: REPO,
                pr: 1,
                sha: "h1",
                author: Some("Ann"),
                pinned: None,
            },
            &Ask {
                subject: "[s1] review".to_owned(),
                body: "review 1".to_owned(),
            },
            T0,
        )
        .unwrap();
        assign(&db, KEY, T0).unwrap();
        let panes = Panes::default();
        panes.set("Sam", "idle");
        panes.set("Rex", "idle");
        Fx {
            db: Mutex::new(db),
            panes,
            told: Told::default(),
        }
    }

    async fn tick(&self, at: f64, memory: &mut PoolMemory) -> Vec<String> {
        watch_held(&self.db, KEY, at, self, &self.told, memory)
            .await
            .unwrap()
    }

    /// The open request and who holds it.
    fn held(&self) -> (RequestState, Option<String>) {
        let r = &open_requests(&self.db.lock().unwrap(), KEY).unwrap()[0];
        (r.state, r.reviewer.clone())
    }

    fn told_to(&self, name: &str) -> Vec<(String, String)> {
        self.told
            .sent()
            .into_iter()
            .filter(|(session, _)| session == name)
            .collect()
    }
}

#[tokio::test]
async fn an_idle_reviewer_is_nudged_once_past_the_window_and_the_verdict_settles_it() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
    // The idle clock starts at the first pass that sees it idle; within the window, nothing.
    assert_eq!(fx.tick(T0, &mut memory).await, Vec::<String>::new());
    assert_eq!(
        fx.tick(T0 + 2.0 * MIN, &mut memory).await,
        Vec::<String>::new()
    );
    // Past it: one nudge, naming the head and the tool.
    let out = fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    assert_eq!(out, [format!("Sam: nudged for {REPO}#1 h1")]);
    let nudge = fx.told_to("Sam");
    assert_eq!(nudge.len(), 1);
    assert_eq!(
        head(&nudge[0]),
        "[s1] review held: Les-Sherpas/overlord#1 h1"
    );
    assert!(
        body(&nudge[0]).contains("review_verdict"),
        "{}",
        body(&nudge[0])
    );
    // Still idle less than a window after the nudge: never a second nudge.
    assert_eq!(
        fx.tick(T0 + WINDOW + 2.0 * MIN, &mut memory).await,
        Vec::<String>::new()
    );
    // A verdict settles the request: the pass closes it and touches nothing.
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET state='closed', note='approved by Sam' WHERE workspace=?",
            [KEY],
        )
        .unwrap();
    assert_eq!(
        fx.tick(T0 + 4.0 * WINDOW, &mut memory).await,
        Vec::<String>::new()
    );
    assert!(fx.told_to("Lead").is_empty());
    assert!(memory.idle_since.is_empty(), "{:?}", memory.idle_since);
}

#[tokio::test]
async fn a_nudge_whose_send_failed_is_retried_on_the_next_pass() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.told.refuse(Some("no agent"));
    fx.tick(T0, &mut memory).await;
    assert_eq!(
        fx.tick(T0 + WINDOW + 1.0, &mut memory).await,
        Vec::<String>::new()
    );
    assert!(fx.held().1.is_some());
    fx.told.refuse(None);
    assert_eq!(
        fx.tick(T0 + WINDOW + 2.0, &mut memory).await,
        [format!("Sam: nudged for {REPO}#1 h1")]
    );
}

#[tokio::test]
async fn a_second_window_still_idle_takes_the_review_back_hands_it_on_and_tells_the_main_session_once()
 {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    // Still idle a window after the nudge: taken back, Sam passed over, Lead told.
    let out = fx.tick(T0 + 2.0 * WINDOW + 2.0, &mut memory).await;
    assert_eq!(out, [format!("Sam: {REPO}#1 h1 taken back, no verdict")]);
    assert_eq!(fx.held(), (RequestState::Waiting, None));
    let told = fx.told_to("Lead");
    assert_eq!(told.len(), 1);
    assert_eq!(
        head(&told[0]),
        "[reviewers] review taken back from Sam: Les-Sherpas/overlord#1 h1"
    );
    // The queue hands it to Rex, never back to Sam: Sam is passed over while Rex lives.
    let assigned = assign(&fx.db.lock().unwrap(), KEY, T0 + 2.0 * WINDOW + 3.0).unwrap();
    assert_eq!(
        assigned
            .iter()
            .map(|a| a.reviewer.as_str())
            .collect::<Vec<_>>(),
        ["Rex"]
    );
    // Rex holds it now, and its own window nudges it: the clock is per assignment.
    fx.panes.set("Rex", "idle");
    assert_eq!(
        fx.tick(T0 + 2.0 * WINDOW + 3.0, &mut memory).await,
        Vec::<String>::new()
    );
    assert_eq!(
        fx.tick(T0 + 5.0 * WINDOW, &mut memory).await,
        [format!("Rex: nudged for {REPO}#1 h1")]
    );
}

#[tokio::test]
async fn a_reviewer_passed_over_twice_in_a_row_is_taken_back_once_and_told_once() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    fx.tick(T0 + 2.0 * WINDOW + 2.0, &mut memory).await;
    assign(&fx.db.lock().unwrap(), KEY, T0 + 2.0 * WINDOW + 3.0).unwrap();
    // Rex dies mid-review and Sam is the only live reviewer: Sam gets it back, though passed over.
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE sessions SET pane=NULL WHERE workspace=? AND name='Rex'",
            [KEY],
        )
        .unwrap();
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET state='waiting', reviewer=NULL, assigned_ts=NULL WHERE workspace=?",
            [KEY],
        )
        .unwrap();
    let assigned = assign(&fx.db.lock().unwrap(), KEY, T0 + 4.0 * WINDOW).unwrap();
    assert_eq!(assigned.len(), 1, "the only live reviewer takes it back");
    assert_eq!(assigned[0].reviewer, "Sam");
    // Sam idles on it through both windows again: one more nudge, and no second notice to Lead.
    fx.tick(T0 + 4.0 * WINDOW, &mut memory).await;
    assert_eq!(
        fx.tick(T0 + 5.0 * WINDOW, &mut memory).await,
        [format!("Sam: nudged for {REPO}#1 h1")]
    );
    let out = fx.tick(T0 + 6.0 * WINDOW + 1.0, &mut memory).await;
    assert_eq!(out, [format!("Sam: {REPO}#1 h1 taken back, no verdict")]);
    assert_eq!(fx.told_to("Lead").len(), 1);
    assert_eq!(fx.held(), (RequestState::Waiting, None));
}

#[tokio::test]
async fn a_working_reviewer_is_never_nudged_and_its_idle_clock_restarts_after_the_turn() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.panes.set("Sam", "working");
    assert_eq!(
        fx.tick(T0 + 10.0 * WINDOW, &mut memory).await,
        Vec::<String>::new()
    );
    assert!(fx.told_to("Sam").is_empty());
    assert!(memory.idle_since.is_empty(), "{:?}", memory.idle_since);
    // Its turn ends at T0+11 windows: the window counts from then, not from the assignment.
    fx.panes.set("Sam", "idle");
    assert_eq!(
        fx.tick(T0 + 11.0 * WINDOW, &mut memory).await,
        Vec::<String>::new()
    );
    assert_eq!(
        fx.tick(T0 + 11.0 * WINDOW + 2.0 * MIN, &mut memory).await,
        Vec::<String>::new(),
        "under a window from the turn's end"
    );
    assert_eq!(
        fx.tick(T0 + 11.0 * WINDOW + WINDOW + 1.0, &mut memory)
            .await,
        [format!("Sam: nudged for {REPO}#1 h1")]
    );
}

#[tokio::test]
async fn a_reviewer_never_seen_idle_through_the_host_is_left_alone() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    // The host knows no pane for Sam: nothing is known, so nothing moves.
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE sessions SET pane=NULL WHERE workspace=? AND name='Sam'",
            [KEY],
        )
        .unwrap();
    assert_eq!(
        fx.tick(T0 + 10.0 * WINDOW, &mut memory).await,
        Vec::<String>::new()
    );
    assert!(fx.told.sent().is_empty());
}

// ---------------------------------------------------------------------------------------------------------------
// the supervisor: a reviewer working too long on one review

#[derive(Debug, Default)]
struct Trees;

impl ProcessTrees for Trees {
    fn read(&self, _roots: &[u32]) -> BTreeMap<u32, TreeReading> {
        BTreeMap::new()
    }
}

/// One supervisor pass with every reviewer read as `state`.
async fn pass(fx: &Fx, now: f64, state: LiveState) -> Vec<String> {
    let mut observed = Observed::default();
    observed.states.insert("Sam".to_owned(), state);
    let exec = FakeExec::new();
    let trees = Trees;
    check(&StagnationDeps {
        db: &fx.db,
        key: KEY,
        now,
        notify: &fx.told,
        observed: &observed,
        processes: None,
        trees: &trees,
        exec: &exec,
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_reviewer_working_past_the_limit_on_one_review_is_told_once_and_escalated_once() {
    let fx = Fx::new();
    let told = pass(&fx, T0 + 31.0 * MIN, LiveState::Working).await;
    assert_eq!(told, [format!("stalled {REPO}#1 h1")]);
    let sent = fx.told_to("Lead");
    assert_eq!(sent.len(), 1);
    assert!(head(&sent[0]).contains("stalled review"), "{}", sent[0].1);
    assert!(
        body(&sent[0]).contains("still working on it"),
        "{}",
        body(&sent[0])
    );
    // A second pass inside the escalation window: nothing more.
    assert!(
        pass(&fx, T0 + 40.0 * MIN, LiveState::Working)
            .await
            .is_empty(),
        "one notice per episode"
    );
    // Past `supervisor.stall.escalate-minutes` after the first: one reminder, then never again.
    let later = T0 + 95.0 * MIN;
    assert_eq!(
        pass(&fx, later, LiveState::Working).await,
        [format!("stalled-again {REPO}#1 h1")]
    );
    assert_eq!(fx.told_to("Lead").len(), 2);
    assert!(
        pass(&fx, later + 60.0 * MIN, LiveState::Working)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_reviewer_idle_or_under_the_limit_is_never_reported_by_the_supervisor() {
    let fx = Fx::new();
    assert!(
        pass(&fx, T0 + 20.0 * MIN, LiveState::Working)
            .await
            .is_empty(),
        "under the working limit"
    );
    assert!(
        pass(&fx, T0 + 60.0 * MIN, LiveState::Idle).await.is_empty(),
        "an idle reviewer is the pool's to judge"
    );
    assert!(fx.told.sent().is_empty());
}

#[tokio::test]
async fn the_working_limit_comes_from_the_reviewer_setting() {
    let fx = Fx::new();
    store_value(
        &fx.db.lock().unwrap(),
        KEY,
        "reviewers.working-held-minutes",
        "10",
        T0,
    )
    .unwrap();
    let told = pass(&fx, T0 + 11.0 * MIN, LiveState::Working).await;
    assert_eq!(told, [format!("stalled {REPO}#1 h1")]);
}

#[tokio::test]
async fn the_idle_window_comes_from_the_reviewer_setting_and_a_stopped_workspace_is_left_alone() {
    let fx = Fx::new();
    store_value(
        &fx.db.lock().unwrap(),
        KEY,
        "reviewers.idle-held-minutes",
        "10",
        T0,
    )
    .unwrap();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    assert_eq!(
        fx.tick(T0 + 5.0 * MIN, &mut memory).await,
        Vec::<String>::new()
    );
    assert_eq!(
        fx.tick(T0 + 10.0 * MIN + 1.0, &mut memory).await,
        [format!("Sam: nudged for {REPO}#1 h1")]
    );
    // Stopped: the pass neither nudges nor takes back, whatever the clock.
    let fx2 = Fx::new();
    fx2.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![T0, KEY],
        )
        .unwrap();
    let mut memory2 = PoolMemory::default();
    assert_eq!(
        fx2.tick(T0 + 10.0 * WINDOW, &mut memory2).await,
        Vec::<String>::new()
    );
    assert!(fx2.told.sent().is_empty());
}

/// The nudge names the exact head and tool so the reviewer cannot answer on another one.
#[tokio::test]
async fn the_nudge_carries_the_repo_pr_sha_and_the_verdict_tool() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    let nudge = &fx.told_to("Sam")[0];
    for wanted in [
        "`repo` `Les-Sherpas/overlord`",
        "`pr` 1",
        "`sha` `h1`",
        "`review_verdict`",
    ] {
        assert!(body(nudge).contains(wanted), "{wanted} in {}", body(nudge));
    }
}

/// The memory keeps only the requests still held: a closed one leaves nothing behind.
#[tokio::test]
async fn the_idle_clock_is_dropped_for_a_request_no_longer_held() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    assert_eq!(memory.idle_since.len(), 1);
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET state='closed' WHERE workspace=?",
            [KEY],
        )
        .unwrap();
    fx.tick(T0 + 2.0 * WINDOW, &mut memory).await;
    assert!(memory.idle_since.is_empty(), "{:?}", memory.idle_since);
}

/// A reviewer that holds nothing is not looked at, and a standing profile's row is not a ticket session.
#[tokio::test]
async fn a_reviewer_holding_nothing_is_never_nudged() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    assert!(
        held_by(&fx.db.lock().unwrap(), KEY, "Rex")
            .unwrap()
            .is_none()
    );
    fx.panes.set("Rex", "idle");
    fx.tick(T0, &mut memory).await;
    assert_eq!(
        fx.tick(T0 + WINDOW + 1.0, &mut memory).await,
        [format!("Sam: nudged for {REPO}#1 h1")],
        "only Sam's nudge"
    );
    assert!(fx.told_to("Rex").is_empty());
}

/// A request reassigned between the pass's read and its write is left to its new reviewer: never taken back from it,
/// never marked nudged for it.
#[tokio::test]
async fn a_request_reassigned_since_it_was_read_is_neither_taken_back_nor_marked_nudged() {
    let fx = Fx::new();
    let read = open_requests(&fx.db.lock().unwrap(), KEY).unwrap()[0].clone();
    assert_eq!(read.reviewer.as_deref(), Some("Sam"));
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET reviewer='Rex' WHERE workspace=?",
            [KEY],
        )
        .unwrap();
    let db = fx.db.lock().unwrap();
    assert_eq!(
        take_back_silent(&db, KEY, &read, T0 + 10.0 * WINDOW, "Sam idle").unwrap(),
        SilentTakeBack::Moved
    );
    mark_nudged(&db, read.id, "Sam", T0).unwrap();
    let now = &open_requests(&db, KEY).unwrap()[0];
    assert_eq!(
        (now.state, now.reviewer.as_deref(), now.nudged_ts),
        (RequestState::Assigned, Some("Rex"), None)
    );
}

impl Fx {
    /// PR 2 of `s2`, requested pinned to Sam: handed to Sam at once although it still holds PR 1's review.
    fn add_pinned_second_request(&self) {
        let db = self.db.lock().unwrap();
        add_ticket(
            &db,
            KEY,
            &NewTicket {
                slug: "s2",
                title: "s2",
                body: "",
                session: Some("Ann"),
                ..NewTicket::default()
            },
            T0,
        )
        .unwrap();
        ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 2,
                slug: "s2",
                session: "Ann",
                head: "h2",
            },
            T0,
        );
        request_merge(
            &db,
            KEY,
            MergeAsk {
                slug: "s2",
                repo: REPO,
                pr: 2,
                sha: "h2",
                author: Some("Ann"),
                pinned: Some("Sam"),
            },
            &Ask {
                subject: "[s2] review".to_owned(),
                body: "review 2".to_owned(),
            },
            T0 + 1.0,
        )
        .unwrap();
        assign(&db, KEY, T0 + 2.0).unwrap();
    }

    fn held_by_sam(&self) -> Vec<String> {
        let db = self.db.lock().unwrap();
        crate::reviewer::requests::held_requests(&db, KEY, "Sam")
            .unwrap()
            .iter()
            .map(|r| r.sha.clone().unwrap_or_default())
            .collect()
    }
}

#[tokio::test]
async fn a_verdict_recorded_after_the_nudge_settles_the_request_before_any_take_back() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    assert_eq!(fx.told_to("Sam").len(), 1);
    record_verdict(
        &fx.db.lock().unwrap(),
        KEY,
        &NewVerdict {
            severe: false,
            repo: REPO,
            pr: 1,
            sha: "h1",
            reviewer: "Sam",
            verdict: Verdict::Approved,
            note: "ok",
        },
        T0 + WINDOW + 30.0,
    )
    .unwrap();
    assert_eq!(
        fx.tick(T0 + 2.0 * WINDOW + 5.0, &mut memory).await,
        Vec::<String>::new()
    );
    assert!(
        open_requests(&fx.db.lock().unwrap(), KEY)
            .unwrap()
            .is_empty()
    );
    assert!(fx.told_to("Lead").is_empty());
}

#[tokio::test]
async fn a_verdict_in_the_gap_after_the_pass_read_the_request_stops_the_take_back() {
    let fx = Fx::new();
    let read = open_requests(&fx.db.lock().unwrap(), KEY).unwrap()[0].clone();
    record_verdict(
        &fx.db.lock().unwrap(),
        KEY,
        &NewVerdict {
            severe: false,
            repo: REPO,
            pr: 1,
            sha: "h1",
            reviewer: "Sam",
            verdict: Verdict::Changes,
            note: "fix",
        },
        T0 + 5.0,
    )
    .unwrap();
    assert_eq!(
        take_back_silent(
            &fx.db.lock().unwrap(),
            KEY,
            &read,
            T0 + 10.0 * WINDOW,
            "idle"
        )
        .unwrap(),
        SilentTakeBack::Moved
    );
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
}

#[tokio::test]
async fn a_nudged_reviewer_that_works_then_idles_again_is_taken_back_after_one_more_idle_window() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    fx.panes.set("Sam", "working");
    assert_eq!(
        fx.tick(T0 + 10.0 * WINDOW, &mut memory).await,
        Vec::<String>::new()
    );
    fx.panes.set("Sam", "idle");
    fx.tick(T0 + 11.0 * WINDOW, &mut memory).await;
    assert_eq!(
        fx.tick(T0 + 12.0 * WINDOW + 1.0, &mut memory).await,
        [format!("Sam: {REPO}#1 h1 taken back, no verdict")],
        "its one nudge was already spent: no second warning"
    );
    assert_eq!(fx.told_to("Sam").len(), 1);
}

#[tokio::test]
async fn a_restart_with_the_nudge_already_stored_never_nudges_twice() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    assert_eq!(fx.told_to("Sam").len(), 1);
    // overlordd restarts: the idle clock is gone, the stored nudge is not.
    let mut after_restart = PoolMemory::default();
    assert_eq!(
        fx.tick(T0 + 5.0 * WINDOW, &mut after_restart).await,
        Vec::<String>::new()
    );
    assert_eq!(
        fx.tick(T0 + 6.0 * WINDOW + 1.0, &mut after_restart).await,
        [format!("Sam: {REPO}#1 h1 taken back, no verdict")]
    );
    assert_eq!(fx.told_to("Sam").len(), 1, "never a second nudge");
}

#[tokio::test]
async fn a_blocked_missing_or_unanswering_host_pane_never_starts_the_clock() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    for state in ["blocked", "working"] {
        fx.panes.set("Sam", state);
        fx.tick(T0, &mut memory).await;
        assert_eq!(
            fx.tick(T0 + 10.0 * WINDOW, &mut memory).await,
            Vec::<String>::new(),
            "{state}"
        );
    }
    fx.panes.forget("Sam");
    assert_eq!(
        fx.tick(T0 + 20.0 * WINDOW, &mut memory).await,
        Vec::<String>::new(),
        "no pane"
    );
    fx.panes.set("Sam", "idle");
    *fx.panes.down.lock().unwrap() = true;
    assert_eq!(
        fx.tick(T0 + 30.0 * WINDOW, &mut memory).await,
        Vec::<String>::new(),
        "an unanswering host"
    );
    assert!(memory.idle_since.is_empty(), "{:?}", memory.idle_since);
    assert!(fx.told.sent().is_empty());
}

#[tokio::test]
async fn a_take_back_whose_notice_to_the_main_session_failed_is_told_once_the_send_works() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    fx.told.refuse(Some("no agent"));
    let out = fx.tick(T0 + 2.0 * WINDOW + 2.0, &mut memory).await;
    assert_eq!(out, [format!("Sam: {REPO}#1 h1 taken back, no verdict")]);
    assert!(fx.told_to("Lead").is_empty(), "the send was refused");
    assert_eq!(memory.untold.len(), 1);
    fx.told.refuse(None);
    fx.tick(T0 + 2.0 * WINDOW + 3.0, &mut memory).await;
    assert_eq!(fx.told_to("Lead").len(), 1);
    assert!(memory.untold.is_empty());
    fx.tick(T0 + 2.0 * WINDOW + 4.0, &mut memory).await;
    assert_eq!(fx.told_to("Lead").len(), 1, "told once");
}

#[tokio::test]
async fn a_malformed_passed_over_reads_as_none_and_never_fails_the_queue() {
    let fx = Fx::new();
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET passed_over='not json' WHERE workspace=?",
            [KEY],
        )
        .unwrap();
    let read = open_requests(&fx.db.lock().unwrap(), KEY).unwrap();
    assert_eq!(read.len(), 1);
    assert!(read[0].passed_over.is_empty());
}

#[tokio::test]
async fn a_reviewer_holding_two_reviews_is_reported_working_on_the_first_only_from_when_it_reached_it()
 {
    let fx = Fx::new();
    fx.add_pinned_second_request();
    assert_eq!(fx.held_by_sam(), ["h1", "h2"], "PR 2 is queued on Sam");
    // Sam works PR 1 for 31 minutes: PR 1 is reported, PR 2 (assigned at once, not begun) is not.
    let told = pass(&fx, T0 + 31.0 * MIN, LiveState::Working).await;
    assert_eq!(told, [format!("stalled {REPO}#1 h1")]);
    // PR 1 closes at minute 35: PR 2's clock starts then, not at its assignment.
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET state='closed', closed_ts=? WHERE workspace=? AND sha='h1'",
            rusqlite::params![T0 + 35.0 * MIN, KEY],
        )
        .unwrap();
    assert_eq!(
        pass(&fx, T0 + 36.0 * MIN, LiveState::Working).await,
        Vec::<String>::new(),
        "PR 2 was begun a minute ago"
    );
    assert_eq!(
        pass(&fx, T0 + 66.0 * MIN, LiveState::Working).await,
        [format!("stalled {REPO}#2 h2")],
        "30 minutes past minute 35"
    );
}

#[tokio::test]
async fn the_pool_reads_a_second_held_review_from_when_its_reviewer_reached_it() {
    let fx = Fx::new();
    fx.add_pinned_second_request();
    let view = |at: f64| {
        serde_json::to_value(
            crate::reviewer::show::pool_view(&fx.db.lock().unwrap(), KEY, at).unwrap(),
        )
        .unwrap()
    };
    // Sam holds PR 1 since T0 and PR 2 since T0+2s: held_minutes is Sam's current review, PR 1's.
    assert_eq!(view(T0 + 12.0 * MIN)["reviewers"][0]["held_minutes"], 12);
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE review_requests SET state='closed', closed_ts=? WHERE workspace=? AND sha='h1'",
            rusqlite::params![T0 + 10.0 * MIN, KEY],
        )
        .unwrap();
    assert_eq!(
        view(T0 + 12.0 * MIN)["reviewers"][0]["held_minutes"],
        2,
        "PR 2 began when PR 1 closed"
    );
}

#[tokio::test]
async fn both_reviews_of_an_idle_reviewer_are_nudged_and_taken_back_each_on_its_own() {
    let fx = Fx::new();
    fx.add_pinned_second_request();
    let mut memory = PoolMemory::default();
    fx.tick(T0, &mut memory).await;
    let out = fx.tick(T0 + WINDOW + 1.0, &mut memory).await;
    assert_eq!(out.len(), 2, "{out:?}");
    let out = fx.tick(T0 + 2.0 * WINDOW + 2.0, &mut memory).await;
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(fx.held_by_sam().is_empty());
}
