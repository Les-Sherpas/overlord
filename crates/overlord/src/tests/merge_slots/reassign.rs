//! A ticket reassigned to another session takes its live merge slots with it: the new session updates and marks them
//! ready, the old one no longer can, and the orchestrator is told. Merged and cancelled slots keep their session.

use super::*;
use crate::merge::slots::holds_call;

const BOB: &str = "Bob";

impl Suite {
    /// Bob, a second worker the ticket can go to.
    fn with_bob(&self) {
        add_worker(
            &self.db(),
            KEY,
            NewSession {
                name: BOB,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
}

#[test]
fn an_assign_moves_a_called_slot_and_its_merge_right_and_tells_the_orchestrator_to_call_it_again() {
    let s = Suite::new();
    s.with_bob();
    s.slot_with_reviewer();
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET state='called', called_ts=?1, expires_ts=?2 WHERE workspace=?3 AND slot_no=1",
            rusqlite::params![T0, T0 + 3600.0, KEY],
        )
        .unwrap();
    let now = T0 + 60.0;
    assert!(holds_call(&s.db(), KEY, ANN, REPO, 10, now).unwrap());

    let assigned = s.run_as(
        Some(MAIN),
        &[
            "subject",
            "assign",
            "--project",
            KEY,
            "--slug",
            "fix-one",
            "--session",
            BOB,
        ],
    );
    assert_eq!(assigned.code, 0, "{}{}", assigned.out, assigned.err);
    assert_eq!(assigned.json()["session"], json!(BOB));

    assert!(holds_call(&s.db(), KEY, BOB, REPO, 10, now).unwrap());
    assert!(!holds_call(&s.db(), KEY, ANN, REPO, 10, now).unwrap());
    let told = s.told_to(ORCH);
    assert!(
        told.iter().any(|t| t.contains(
            "Slot #1 of `fix-one` moved from Ann to Bob with its ticket: Bob now updates, marks ready and merges it. \
             Its call notice went to Ann: `merge revoke` it; once Bob marks it ready again, call it again."
        )),
        "{told:?}"
    );
}

#[test]
fn a_reassigned_ticket_moves_its_live_slots_to_the_new_session_and_leaves_finished_ones() {
    let s = Suite::new();
    s.with_bob();
    s.pr_body(REPO, 10, "OPEN", "main", SHA, "Ticket: fix-one\n");
    let live = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(live, 10).code, 0);
    let cancelled = s.order("fix-one", &[]).slot();
    assert_eq!(s.cancel(cancelled).code, 0);
    let merged = s.order("fix-one", &[]).slot();
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET state='merged' WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, merged],
        )
        .unwrap();

    let moved = s.run_as(
        Some(MAIN),
        &[
            "subject",
            "reassign",
            "--project",
            KEY,
            "--slug",
            "fix-one",
            "--to",
            BOB,
        ],
    );
    assert_eq!(moved.code, 0, "{}{}", moved.out, moved.err);
    assert_eq!(moved.json()["slots"], json!([live]));

    let old = s.update(live, &["--ready"]);
    assert_eq!(old.code, 1, "{}", old.out);
    assert!(old.error().contains("belongs to Bob"), "{}", old.out);
    let new = s.merge(
        Some(BOB),
        "update",
        &["--slot", &live.to_string(), "--ready"],
    );
    assert_eq!(new.code, 0, "{}{}", new.out, new.err);
    assert_eq!(new.json()["state"], "ready");

    let held: Vec<(i64, String, String)> = [live, cancelled, merged]
        .into_iter()
        .map(|n| {
            let slot = s.slot(n);
            (n, slot.session, slot.state.as_str().to_owned())
        })
        .collect();
    assert_eq!(
        held,
        [
            (live, BOB.to_owned(), "ready".to_owned()),
            (cancelled, ANN.to_owned(), "cancelled".to_owned()),
            (merged, ANN.to_owned(), "merged".to_owned()),
        ]
    );
    let told = s.told_to(ORCH);
    assert!(
        told.iter().any(|t| t.contains(&format!(
            "Slot #{live} of `fix-one` moved from Ann to Bob with its ticket: Bob now updates, marks ready and merges it."
        ))),
        "{told:?}"
    );
}
