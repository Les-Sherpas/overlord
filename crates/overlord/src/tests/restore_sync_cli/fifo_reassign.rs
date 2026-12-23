use super::*;

use crate::merge::slots::slot_of_no;
use crate::store::task_deps::{declare, open_of, resolve};
use crate::store::tickets::assign;
use crate::swarm::start::set_pending;
use crate::tests::slot_support::{ReadySlot, ready_slot};

const TO_BOB: ReassignTo<'static> = ReassignTo {
    session: "Bob",
    reason: None,
};
const ANN_PROMPT: &str = "Ann's queued start";
const BOB_PROMPT: &str = "Bob's queued start";

// All tickets share T0, so `ahead` precedes `s1`, which precedes `tail` by slug.
fn queued_fixture(sibling: &str) -> Fixture {
    let f = reassign_fixture();
    {
        let db = f.swarm.db();
        ticket(&db, sibling, Some("Bob"));
        set_pending(&db, KEY, sibling, BOB_PROMPT).unwrap();
        set_pending(&db, KEY, "s1", ANN_PROMPT).unwrap();
    }
    f
}

fn remote_holder(f: &Fixture) -> u32 {
    f.exec(
        "UPDATE sessions SET node='node' WHERE workspace=? AND name='Ann'",
        [KEY],
    );
    let mut rpc = f.rpc.lock().unwrap();
    rpc.placed.insert("Ann".to_owned());
    rpc.sessions["Ann"].pid
}

fn held_slot(f: &Fixture) -> i64 {
    ready_slot(
        &f.swarm.db(),
        KEY,
        &ReadySlot {
            repo: "owner/repo",
            base: "main",
            pr: 10,
            slug: "s1",
            session: "Ann",
            head: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        },
        T0,
    )
    .slot_no
}

fn assert_unchanged(f: &Fixture, slot: i64) {
    assert_eq!(holder(f).as_deref(), Some("Ann"));
    let db = f.swarm.db();
    assert_eq!(
        pending(&db, KEY, "s1").unwrap().as_deref(),
        Some(ANN_PROMPT)
    );
    assert_eq!(
        pending(&db, KEY, "ahead").unwrap().as_deref(),
        Some(BOB_PROMPT)
    );
    assert_eq!(slot_of_no(&db, KEY, slot).unwrap().unwrap().session, "Ann");
}

#[tokio::test]
async fn reassign_refuses_a_fifo_cycle_before_contacting_the_host() {
    // The host fails even a routing read: only a database preflight can report the cycle.
    let f = queued_fixture("ahead").unreachable();
    let slot = held_slot(&f);
    let pid = f.rpc.lock().unwrap().sessions["Ann"].pid;
    {
        let db = f.swarm.db();
        ticket(&db, "bridge", None);
        declare(&db, KEY, "ahead", "bridge", "needs its review", "Bob", T0).unwrap();
        declare(&db, KEY, "bridge", "s1", "needs its change", "user", T0).unwrap();
    }

    let no_signal = |_| panic!("a FIFO refusal must not signal the holder");
    let e = reassign_ticket(&f.swarm, KEY, "s1", TO_BOB, Duration::ZERO, &no_signal)
        .await
        .unwrap_err();

    assert!(matches!(e, Error::Refused { .. }));
    assert!(e.message().contains("cycle"), "{e}");
    assert!(e.message().contains("ahead → bridge → s1"), "{e}");
    assert_unchanged(&f, slot);
    let rpc = f.rpc.lock().unwrap();
    assert!(rpc.sessions["Ann"].running);
    assert_eq!(rpc.sessions["Ann"].pid, pid);
}

#[tokio::test]
async fn reassign_can_move_a_ticket_ahead_of_a_later_pending_ticket_that_waits_on_it() {
    let f = queued_fixture("tail");
    declare(
        &f.swarm.db(),
        KEY,
        "tail",
        "s1",
        "needs its change",
        "Bob",
        T0,
    )
    .unwrap();

    let no_pid_fallback = |_| panic!("the local holder must not use a raw PID");
    let out = reassign_ticket(
        &f.swarm,
        KEY,
        "s1",
        TO_BOB,
        Duration::from_secs(1),
        &no_pid_fallback,
    )
    .await
    .unwrap();

    assert_eq!(out["to"], "Bob");
    assert_eq!(holder(&f).as_deref(), Some("Bob"));
    let db = f.swarm.db();
    let prompt = pending(&db, KEY, "s1").unwrap().unwrap();
    assert!(prompt.contains("Reassigned to you: `s1`"), "{prompt}");
    assert_eq!(
        pending(&db, KEY, "tail").unwrap().as_deref(),
        Some(BOB_PROMPT)
    );
}

#[tokio::test]
async fn reassign_rechecks_fifo_after_term_without_committing_over_a_new_wait() {
    let f = queued_fixture("ahead");
    let slot = held_slot(&f);
    let pid = remote_holder(&f);
    let db = Arc::clone(&f.swarm.db);
    let kill = killing(Arc::clone(&f.rpc));
    let stop = move |seen| {
        assert_eq!(seen, pid);
        // Route and preflight have both passed; this wait is legal while Ann still holds s1.
        declare(
            &db.try_lock().unwrap(),
            KEY,
            "ahead",
            "s1",
            "needs its change",
            "Bob",
            T0,
        )?;
        kill(seen)
    };

    let e = reassign_ticket(&f.swarm, KEY, "s1", TO_BOB, Duration::ZERO, &stop)
        .await
        .unwrap_err();

    assert!(matches!(e, Error::Refused { .. }));
    assert!(e.message().contains("cycle"), "{e}");
    assert!(e.message().contains("ahead → s1"), "{e}");
    assert_unchanged(&f, slot);
    let waits = open_of(&f.swarm.db(), KEY, "ahead").unwrap();
    assert_eq!(waits.first().unwrap().on_slug, "s1");

    // No generic remote spawn: it could lose the holder's profile or worktree. The
    // refusal leaves enough durable state to retry the actual handoff after clearing the wait.
    assert!(
        e.message()
            .contains("overlord subject reassign s1 --to Bob"),
        "{e}"
    );
    {
        let rpc = f.rpc.lock().unwrap();
        assert_eq!(rpc.calls, ["kill Ann"]);
        assert!(!rpc.sessions.contains_key("Ann"));
    }
    resolve(&f.swarm.db(), KEY, "ahead", "s1", "user", T0).unwrap();
    let no_signal = |_| panic!("a stopped holder has no child to signal again");
    let out = reassign_ticket(&f.swarm, KEY, "s1", TO_BOB, Duration::ZERO, &no_signal)
        .await
        .unwrap();
    assert_eq!(out["stopped"], Value::Null);
    assert_eq!(holder(&f).as_deref(), Some("Bob"));
    let db = f.swarm.db();
    assert_eq!(slot_of_no(&db, KEY, slot).unwrap().unwrap().session, "Bob");
    let prompt = pending(&db, KEY, "s1").unwrap().unwrap();
    assert!(prompt.contains("Reassigned to you: `s1`"), "{prompt}");
}

#[tokio::test]
async fn reassign_does_not_commit_after_the_stopped_ticket_left_and_returned() {
    let f = reassign_fixture();
    set_pending(&f.swarm.db(), KEY, "s1", ANN_PROMPT).unwrap();
    f.exec(
        "UPDATE subjects SET started_ts=? WHERE workspace=? AND slug='s1'",
        rusqlite::params![T0, KEY],
    );
    let pid = remote_holder(&f);
    let db = Arc::clone(&f.swarm.db);
    let kill = killing(Arc::clone(&f.rpc));
    let stop = move |seen| {
        assert_eq!(seen, pid);
        {
            let db = db.try_lock().unwrap();
            // The round trip leaves the visible holder and prompt as they were.
            assign(&db, KEY, "s1", "Bob", T0)?;
            assign(&db, KEY, "s1", "Ann", T0)?;
        }
        kill(seen)
    };

    let e = reassign_ticket(&f.swarm, KEY, "s1", TO_BOB, Duration::ZERO, &stop)
        .await
        .unwrap_err();

    assert!(matches!(e, Error::Refused { .. }));
    assert!(
        e.message().contains("changed") || e.message().contains("stale"),
        "{e}"
    );
    assert_eq!(holder(&f).as_deref(), Some("Ann"));
    assert_eq!(
        pending(&f.swarm.db(), KEY, "s1").unwrap().as_deref(),
        Some(ANN_PROMPT)
    );
    let rpc = f.rpc.lock().unwrap();
    assert_eq!(rpc.calls, ["kill Ann"]);
    assert!(!rpc.sessions.contains_key("Ann"));
}
