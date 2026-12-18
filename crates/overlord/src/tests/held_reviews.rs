//! The review rule (`idleness::review`, run by `reviewer::held::watch_held`): every `idleness.review-check-minutes` a
//! reviewer holding a pool review is checked; a stale one (idle, or no tool call since the previous check) is nudged,
//! the nudges are counted on the review card, and after `idleness.review-nudges` of them the next stale check opens a
//! broken-agent card (or tells the main session when the reviewer holds no ticket) and takes the review back. A
//! verdict in between settles the request and nothing happens.
#![allow(clippy::assert_is_empty)]

use std::collections::BTreeMap;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::{Db, testdb};
use serde_json::json;

use crate::merge::slots::{NewVerdict, Verdict, record_verdict, reviewed_slot_of_pr};
use crate::reviewer::held::watch_held;
use crate::reviewer::pool::{PoolMemory, PoolOps};
use crate::reviewer::requests::{
    Ask, MergeAsk, RequestState, assign, open_requests, request_merge,
};
use crate::rpc::backend::BoxFuture;
use crate::session_host::{PROGRAM, PaneSession, SessionPane};
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker};
use crate::store::sessions::{NewSession, Session, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add as add_ticket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::notice_support::{Told, body, head};
use crate::tests::slot_support::{ReadySlot, ready_slot};

const KEY: &str = "/test/held";
const REPO: &str = "Les-Sherpas/overlord";
/// The slug as the db stores it (migration step 95): every notice quoting a stored slot, link or request names it so.
const STORED: &str = "les-sherpas/overlord";
const T0: f64 = 1_800_000_000.0;
const MIN: f64 = 60.0;
/// `idleness.review-check-minutes` by default.
const CHECK: f64 = 15.0 * MIN;

/// The session host: one home per reviewer, its status what the test set.
#[derive(Debug, Default)]
struct Panes {
    status: Mutex<BTreeMap<String, String>>,
    /// The session host answers every status read with an error.
    down: Mutex<bool>,
    /// The session file each reviewer's pane runs, by pane.
    files: Mutex<BTreeMap<String, String>>,
}

impl Panes {
    fn forget(&self, name: &str) {
        self.status.lock().unwrap().remove(&format!("p{name}"));
    }

    fn file(&self, name: &str, path: &str) {
        self.files
            .lock()
            .unwrap()
            .insert(format!("p{name}"), path.to_owned());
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
                env_session: self
                    .files
                    .lock()
                    .unwrap()
                    .get(pane)
                    .map(|value| PaneSession {
                        kind: Some("path".to_owned()),
                        value: Some(value.clone()),
                    }),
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

    fn spawn<'a>(&'a self, _key: &'a str, _slot: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async { Err(Error::refused("no spawning in this test")) })
    }

    fn retire<'a>(&'a self, _key: &'a str, _reviewer: &'a Session) -> BoxFuture<'a, ()> {
        Box::pin(async { Err(Error::refused("no retiring in this test")) })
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
                delta_from: None,
            },
            &Ask {
                subject: "[s1] review".to_owned(),
                body: "review 1".to_owned(),
            },
            T0,
        )
        .unwrap();
        assign(&db, KEY, T0).unwrap();
        // The card the engine (slice W) opens on the reviewed ticket when it asks for a review.
        blockers::raise(
            &db,
            KEY,
            &NewBlocker {
                slug: "s1",
                kind: BlockerKind::Wait,
                name: "pool-review-done",
                target: None,
                prose: "review of les-sherpas/overlord#1",
                detail: None,
                owner: None,
                raised_by: "Ann",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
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

    /// The review card of `s1`.
    fn review_card(&self) -> BlockerRow {
        blockers::open_of(&self.db.lock().unwrap(), KEY, "s1")
            .unwrap()
            .into_iter()
            .find(|c| c.name == "pool-review-done")
            .unwrap()
    }

    /// The open cards of `slug` of one kind.
    fn cards(&self, slug: &str, kind: BlockerKind) -> Vec<BlockerRow> {
        blockers::open_of(&self.db.lock().unwrap(), KEY, slug)
            .unwrap()
            .into_iter()
            .filter(|c| c.kind == kind)
            .collect()
    }
}

#[tokio::test]
async fn an_idle_reviewer_is_nudged_every_check_and_the_nudges_are_counted_on_the_review_card() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
    // Nothing before the first check, 15 minutes after the review was handed over.
    assert!(fx.tick(T0, &mut memory).await.is_empty());
    assert!(fx.tick(T0 + CHECK - 1.0, &mut memory).await.is_empty());
    let out = fx.tick(T0 + CHECK, &mut memory).await;
    assert_eq!(out, [format!("Sam: nudged for {STORED}#1 h1")]);
    let nudge = fx.told_to("Sam");
    assert_eq!(nudge.len(), 1);
    assert_eq!(
        head(&nudge[0]),
        "[s1] review held: les-sherpas/overlord#1 h1"
    );
    assert!(
        body(&nudge[0]).contains("Review les-sherpas/overlord#1 h1 is waiting on you")
            && body(&nudge[0]).contains("review_verdict")
            && body(&nudge[0]).contains("`sha` `h1`"),
        "{}",
        body(&nudge[0])
    );
    assert_eq!(fx.review_card().nudges, 1);
    // Not again before the next check.
    assert!(fx.tick(T0 + CHECK + 60.0, &mut memory).await.is_empty());
    assert_eq!(fx.told_to("Sam").len(), 1);
    fx.tick(T0 + 2.0 * CHECK, &mut memory).await;
    assert_eq!(fx.review_card().nudges, 2);
}

#[tokio::test]
async fn after_three_nudges_the_next_stale_check_takes_the_review_back_and_tells_the_main_session_once()
 {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    for n in 1..=3 {
        fx.tick(T0 + f64::from(n) * CHECK, &mut memory).await;
    }
    assert_eq!(fx.review_card().nudges, 3);
    assert_eq!(fx.held().0, RequestState::Assigned);
    // Sam holds no ticket: no card to put, the main session is told.
    let out = fx.tick(T0 + 4.0 * CHECK, &mut memory).await;
    assert_eq!(out, [format!("Sam: {STORED}#1 h1 taken back, no verdict")]);
    assert_eq!(fx.held(), (RequestState::Waiting, None));
    let told = fx.told_to("Lead");
    assert_eq!(told.len(), 1);
    assert_eq!(
        head(&told[0]),
        "[reviewers] review taken back from Sam: les-sherpas/overlord#1 h1"
    );
    // The card stays, its count reset, for the next reviewer.
    assert_eq!(fx.review_card().nudges, 0);
    let assigned = assign(&fx.db.lock().unwrap(), KEY, T0 + 4.0 * CHECK + 1.0).unwrap();
    assert_eq!(
        assigned
            .iter()
            .map(|a| a.reviewer.as_str())
            .collect::<Vec<_>>(),
        ["Rex"]
    );
    assert!(
        fx.tick(T0 + 4.0 * CHECK + 2.0, &mut memory)
            .await
            .is_empty()
    );
    assert_eq!(
        fx.tick(T0 + 5.0 * CHECK + 1.0, &mut memory).await,
        [format!("Rex: nudged for {STORED}#1 h1")]
    );
}

#[tokio::test]
async fn a_reviewer_holding_a_ticket_gets_a_broken_agent_card_on_it_and_the_main_session_is_not_told()
 {
    let fx = Fx::new();
    {
        let db = fx.db.lock().unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, body, session, created_ts) VALUES (?, 'rv', 'rv', '', 'Sam', ?)",
                rusqlite::params![KEY, T0],
            )
            .unwrap();
    }
    let mut memory = PoolMemory::default();
    for n in 1..=4 {
        fx.tick(T0 + f64::from(n) * CHECK, &mut memory).await;
    }
    let cards = fx.cards("rv", BlockerKind::BrokenAgent);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].raised_by, "overlord");
    assert_eq!(fx.held(), (RequestState::Waiting, None));
    assert!(fx.told_to("Lead").is_empty());
}

#[tokio::test]
async fn a_working_reviewer_is_fine_while_it_makes_tool_calls_and_stale_once_it_stops() {
    let fx = Fx::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sam.jsonl");
    fx.panes.set("Sam", "working");
    fx.panes.file("Sam", file.to_str().unwrap());
    let call = |ts: f64| {
        json!({"type": "message", "timestamp": stamp(ts),
            "message": {"role": "assistant", "stopReason": "toolUse", "content": [
                {"type": "toolCall", "id": "c", "name": "read", "arguments": {}}]}})
    };
    let write = |entries: &[serde_json::Value]| {
        let lines: Vec<String> = entries.iter().map(ToString::to_string).collect();
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
    };
    let mut memory = PoolMemory::default();
    write(&[call(T0 + 10.0 * MIN)]);
    assert!(
        fx.tick(T0 + CHECK, &mut memory).await.is_empty(),
        "it called a tool in the window"
    );
    assert_eq!(fx.review_card().nudges, 0);
    // The next check: its newest call is older than the previous check.
    let out = fx.tick(T0 + 2.0 * CHECK + 1.0, &mut memory).await;
    assert_eq!(out, [format!("Sam: nudged for {STORED}#1 h1")]);
    // It works again: the count resets.
    write(&[call(T0 + 40.0 * MIN)]);
    assert!(
        fx.tick(T0 + 3.0 * CHECK + 2.0, &mut memory)
            .await
            .is_empty()
    );
    assert_eq!(fx.review_card().nudges, 0);
}

#[tokio::test]
async fn a_nudge_whose_send_failed_is_retried_on_the_next_pass_and_counts_only_once_sent() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.told.refuse(Some("no agent"));
    assert!(fx.tick(T0 + CHECK, &mut memory).await.is_empty());
    assert_eq!(fx.review_card().nudges, 0);
    fx.told.refuse(None);
    assert_eq!(
        fx.tick(T0 + CHECK + MIN, &mut memory).await,
        [format!("Sam: nudged for {STORED}#1 h1")]
    );
    assert_eq!(fx.review_card().nudges, 1);
}

#[tokio::test]
async fn a_verdict_settles_the_request_before_any_check() {
    let fx = Fx::new();
    let mut memory = PoolMemory::default();
    fx.tick(T0 + CHECK, &mut memory).await;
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
        T0 + CHECK + 30.0,
    )
    .unwrap();
    assert!(fx.tick(T0 + 5.0 * CHECK, &mut memory).await.is_empty());
    assert!(
        open_requests(&fx.db.lock().unwrap(), KEY)
            .unwrap()
            .is_empty()
    );
    assert!(fx.told_to("Lead").is_empty());
    assert_eq!(fx.told_to("Sam").len(), 1);
}

#[tokio::test]
async fn the_check_interval_and_the_nudge_count_come_from_their_settings() {
    let fx = Fx::new();
    {
        let db = fx.db.lock().unwrap();
        store_value(&db, KEY, "idleness.review-check-minutes", "5", T0).unwrap();
        store_value(&db, KEY, "idleness.review-nudges", "1", T0).unwrap();
    }
    let mut memory = PoolMemory::default();
    assert!(fx.tick(T0 + 4.0 * MIN, &mut memory).await.is_empty());
    assert_eq!(
        fx.tick(T0 + 5.0 * MIN, &mut memory).await,
        [format!("Sam: nudged for {STORED}#1 h1")]
    );
    assert_eq!(
        fx.tick(T0 + 10.0 * MIN, &mut memory).await,
        [format!("Sam: {STORED}#1 h1 taken back, no verdict")]
    );
}

#[tokio::test]
async fn a_stopped_workspace_or_an_unanswering_host_leaves_the_review_alone() {
    // Stopped.
    let fx = Fx::new();
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![T0, KEY],
        )
        .unwrap();
    let mut memory = PoolMemory::default();
    assert!(fx.tick(T0 + 10.0 * CHECK, &mut memory).await.is_empty());
    assert!(fx.told.sent().is_empty());
    // Host down, or the pane gone: nothing is known, nothing is done.
    let fx = Fx::new();
    *fx.panes.down.lock().unwrap() = true;
    assert!(fx.tick(T0 + 10.0 * CHECK, &mut memory).await.is_empty());
    *fx.panes.down.lock().unwrap() = false;
    fx.panes.forget("Sam");
    assert!(fx.tick(T0 + 10.0 * CHECK, &mut memory).await.is_empty());
    assert!(fx.told.sent().is_empty());
    assert_eq!(fx.review_card().nudges, 0);
}

fn stamp(ts: f64) -> String {
    overlord_core::state::iso_millis(ts).unwrap()
}

/// `s1`'s review card cleared: its ticket waits on `pr-merged`, as a ready slot's does, and no nudge is counted.
fn without_card(fx: &Fx) {
    let id = fx.review_card().id;
    blockers::clear(&fx.db.lock().unwrap(), KEY, id, "Ann", "pr-merged", T0).unwrap();
}

fn slot_reviewer(fx: &Fx) -> Option<String> {
    reviewed_slot_of_pr(&fx.db.lock().unwrap(), KEY, REPO, 1)
        .unwrap()
        .and_then(|s| s.reviewer)
}

#[tokio::test]
async fn a_review_with_no_card_goes_to_another_reviewer_once_its_reviewer_is_idle_the_stuck_minutes()
 {
    let fx = Fx::new();
    without_card(&fx);
    let mut memory = PoolMemory::default();
    assert!(fx.tick(T0 + CHECK - 1.0, &mut memory).await.is_empty());
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
    assert_eq!(
        fx.tick(T0 + CHECK, &mut memory).await,
        [format!(
            "Sam: {STORED}#1 h1 taken back, stuck, handed to Rex"
        )]
    );
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Rex".to_owned())));
    assert_eq!(slot_reviewer(&fx), Some("Rex".to_owned()));
    assert!(
        fx.told_to("Sam").is_empty(),
        "the stuck reviewer is not nudged"
    );
    assert_eq!(fx.told_to("Rex").len(), 1, "Rex gets the ask");
    let told = fx.told_to("Lead");
    assert_eq!(told.len(), 1);
    assert_eq!(
        head(&told[0]),
        "[reviewers] review taken back from Sam: les-sherpas/overlord#1 h1"
    );
    assert!(
        body(&told[0]).contains("Sam was idle 15 min with no tool call and no verdict")
            && body(&told[0]).contains(
                "The review is handed to Rex, and Sam is passed over for it; a verdict Sam sends on it now is refused"
            ),
        "{}",
        body(&told[0])
    );
    // Rex is not stuck yet: its own clock starts at its hand-over.
    assert!(
        fx.tick(T0 + 2.0 * CHECK - 1.0, &mut memory)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_working_reviewer_with_no_card_is_stuck_only_once_its_last_tool_call_is_the_stuck_minutes_old()
 {
    let fx = Fx::new();
    without_card(&fx);
    store_value(
        &fx.db.lock().unwrap(),
        KEY,
        "idleness.review-stuck-minutes",
        "20",
        T0,
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sam.jsonl");
    let call = json!({"type": "message", "timestamp": stamp(T0 + 10.0 * MIN),
        "message": {"role": "assistant", "stopReason": "toolUse", "content": [
            {"type": "toolCall", "id": "c", "name": "read", "arguments": {}}]}});
    std::fs::write(&file, format!("{call}\n")).unwrap();
    fx.panes.set("Sam", "working");
    fx.panes.file("Sam", file.to_str().unwrap());
    let mut memory = PoolMemory::default();
    assert!(fx.tick(T0 + 25.0 * MIN, &mut memory).await.is_empty());
    assert!(fx.tick(T0 + 30.0 * MIN - 1.0, &mut memory).await.is_empty());
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
    assert_eq!(
        fx.tick(T0 + 30.0 * MIN, &mut memory).await,
        [format!(
            "Sam: {STORED}#1 h1 taken back, stuck, handed to Rex"
        )]
    );
    assert!(
        body(&fx.told_to("Lead")[0]).contains("Sam was working 20 min with no tool call"),
        "{}",
        body(&fx.told_to("Lead")[0])
    );
}

#[tokio::test]
async fn a_stuck_review_with_no_other_live_reviewer_is_handed_back_to_its_reviewer() {
    let fx = Fx::new();
    without_card(&fx);
    fx.db
        .lock()
        .unwrap()
        .conn()
        .execute("UPDATE sessions SET pane=NULL WHERE name='Rex'", [])
        .unwrap();
    let mut memory = PoolMemory::default();
    // The only live reviewer is the one passed over: it gets the review again rather than nobody.
    assert_eq!(
        fx.tick(T0 + CHECK, &mut memory).await,
        [format!(
            "Sam: {STORED}#1 h1 taken back, stuck, handed to Sam"
        )]
    );
    assert_eq!(fx.held(), (RequestState::Assigned, Some("Sam".to_owned())));
    assert!(
        body(&fx.told_to("Lead")[0])
            .contains("No other reviewer is live, so the review is handed back to Sam"),
        "{}",
        body(&fx.told_to("Lead")[0])
    );
}

#[tokio::test]
async fn two_reviews_of_one_ticket_share_its_card_and_a_busy_reviewer_never_resets_a_stale_ones_count()
 {
    let fx = Fx::new();
    {
        let db = fx.db.lock().unwrap();
        ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: "Les-Sherpas/other",
                base: "main",
                pr: 2,
                slug: "s1",
                session: "Ann",
                head: "h2",
            },
            T0,
        );
        request_merge(
            &db,
            KEY,
            MergeAsk {
                slug: "s1",
                repo: "Les-Sherpas/other",
                pr: 2,
                sha: "h2",
                author: Some("Ann"),
                pinned: Some("Rex"),
                delta_from: None,
            },
            &Ask {
                subject: "[s1] review 2".to_owned(),
                body: "review 2".to_owned(),
            },
            T0,
        )
        .unwrap();
        assign(&db, KEY, T0).unwrap();
    }
    // Rex keeps calling tools; Sam stays idle.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rex.jsonl");
    fx.panes.set("Rex", "working");
    fx.panes.file("Rex", file.to_str().unwrap());
    let mut memory = PoolMemory::default();
    for n in 1..=3 {
        let at = T0 + f64::from(n) * CHECK;
        let call = json!({"type": "message", "timestamp": stamp(at - MIN),
            "message": {"role": "assistant", "stopReason": "toolUse", "content": [
                {"type": "toolCall", "id": "c", "name": "read", "arguments": {}}]}});
        std::fs::write(&file, format!("{call}\n")).unwrap();
        assert_eq!(
            fx.tick(at, &mut memory).await,
            [format!("Sam: nudged for {STORED}#1 h1")]
        );
        assert_eq!(fx.review_card().nudges, i64::from(n));
    }
    let at = T0 + 4.0 * CHECK;
    let call = json!({"type": "message", "timestamp": stamp(at - MIN),
        "message": {"role": "assistant", "stopReason": "toolUse", "content": [
            {"type": "toolCall", "id": "c", "name": "read", "arguments": {}}]}});
    std::fs::write(&file, format!("{call}\n")).unwrap();
    assert_eq!(
        fx.tick(at, &mut memory).await,
        [format!("Sam: {STORED}#1 h1 taken back, no verdict")]
    );
    assert!(
        fx.told_to("Rex").is_empty(),
        "the busy reviewer is never nudged"
    );
}
