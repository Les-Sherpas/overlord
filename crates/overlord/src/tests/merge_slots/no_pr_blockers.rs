//! A slot other slots `depends` on that has no pull request yet (`ordered`) blocks them: the held slots' plan lines and
//! their tickets' rows say which slot and for how long, its session is told once after an hour and the main session
//! once after three (`merge::slots::stalled`). A dependency on a slot with a pull request attached is none of this.

use super::plan::{Want, attached, ordered, ready, waiting};
use super::*;

use crate::merge::slots::{
    BlockedBy, MAIN_TOLD_AFTER_SECONDS, OWNER_TOLD_AFTER_SECONDS, plan, tell_no_pr_blockers,
};
use crate::notice::RecordingNotify;

/// Slot #1 for `fix-two`, ordered at `T0 + 1` and never given a pull request, and slots #2 and #3 for `fix-one`,
/// ready on PRs 11 and 12, both naming #1 in their `depends`.
fn blocked(db: &Db) -> (i64, i64, i64) {
    let blocking = ordered(
        db,
        Want {
            slug: "fix-two",
            ..Want::default()
        },
        1.0,
    );
    let held = Want {
        depends: &[blocking],
        ..Want::default()
    };
    (blocking, ready(db, held, 11, 2.0), ready(db, held, 12, 3.0))
}

/// The first line of every notice delivered, as `(session, "[tag] subject")`.
fn heads(told: &RecordingNotify) -> Vec<(String, String)> {
    lock(&told.sent)
        .iter()
        .map(|(session, text)| {
            (
                session.clone(),
                text.lines().next().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

/// One slots-pass round of the no-pull-request notices at `at` seconds after the blocking slot was ordered.
async fn round(db: &Mutex<Db>, told: &RecordingNotify, at: f64) {
    tell_no_pr_blockers(db, told, KEY, T0 + 1.0 + at)
        .await
        .unwrap();
}

#[test]
fn a_slot_held_by_a_dependency_without_a_pull_request_names_it_and_for_how_long() {
    let s = Suite::new();
    let db = s.db();
    let (blocking, first, second) = blocked(&db);

    let board = plan(&db, KEY, T0 + 1.0 + 3.0 * 3600.0 + 600.0).unwrap();
    for held in [first, second] {
        assert_eq!(
            waiting(&board, held),
            format!("waiting on slot #{blocking}: its session has opened no PR for 3h 10m")
        );
    }
    assert_eq!(
        waiting(&board, blocking),
        "no pull request attached yet",
        "the blocking slot's own line is unchanged"
    );
}

#[test]
fn a_tickets_row_carries_the_chain_of_slots_it_waits_behind_with_their_tickets_and_why() {
    let s = Suite::new();
    let db = s.db();
    let (blocking, first, _) = blocked(&db);
    // #4 for fix-one waits behind #2, which waits behind #1: the chain names both, nearest first.
    ready(
        &db,
        Want {
            depends: &[first],
            ..Want::default()
        },
        13,
        4.0,
    );
    let now = T0 + 1.0 + 3.0 * 3600.0 + 600.0;

    let table = crate::swarm::table::table_json(&db, KEY, false, now).unwrap();
    let row = |slug: &str| {
        table
            .subjects
            .iter()
            .find(|t| t.ticket.slug == slug)
            .unwrap()
            .clone()
    };
    assert_eq!(
        row("fix-one").blocked_by,
        [
            BlockedBy {
                slot: first,
                slug: "fix-one".to_owned(),
                reason: "ready, not merged yet".to_owned(),
            },
            BlockedBy {
                slot: blocking,
                slug: "fix-two".to_owned(),
                reason: "no PR for 3h 10m".to_owned(),
            },
        ]
    );
    assert!(
        row("fix-two").blocked_by.is_empty(),
        "the blocking slot's ticket waits behind no slot"
    );
    let json = serde_json::to_value(row("fix-two")).unwrap();
    assert!(
        json.get("blocked_by").is_none(),
        "an empty chain is left out of the row's JSON: {json}"
    );
}

#[test]
fn a_ready_slot_held_by_a_dependency_without_a_pull_request_says_so_on_its_tickets_waiting_fact() {
    let s = Suite::new();
    let db = s.db();
    let (blocking, _, _) = blocked(&db);

    let fact = crate::swarm::waiting_on::waiting_on_one(&db, KEY, "fix-one", T0 + 1.0 + 4800.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        fact.kind,
        crate::swarm::waiting_on::WaitingKind::BaseBusy,
        "{fact:?}"
    );
    assert_eq!(fact.text, format!("Waiting on slot #{blocking} · #12"));
    assert_eq!(
        fact.detail,
        format!("#12 waiting on slot #{blocking}: its session has opened no PR for 1h 20m.")
    );
    assert_eq!(fact.ticket.as_deref(), Some("fix-two"));
}

#[tokio::test]
async fn the_blocking_slots_session_is_told_once_after_an_hour_and_the_main_session_once_after_three()
 {
    let s = Suite::new();
    let (blocking, first, second) = blocked(&s.db());
    let db = Mutex::new(s.db());
    let told = RecordingNotify::default();

    round(&db, &told, OWNER_TOLD_AFTER_SECONDS - 60.0).await;
    assert_eq!(heads(&told), [], "nobody is told before the hour");

    round(&db, &told, OWNER_TOLD_AFTER_SECONDS).await;
    let owner = (
        ANN.to_owned(),
        format!(
            "[fix-two] slot #{blocking} blocks #{first}, #{second}: open its pull request or merge_cancel it"
        ),
    );
    assert_eq!(heads(&told), std::slice::from_ref(&owner));

    round(&db, &told, OWNER_TOLD_AFTER_SECONDS + 600.0).await;
    round(&db, &told, MAIN_TOLD_AFTER_SECONDS - 60.0).await;
    assert_eq!(
        heads(&told),
        std::slice::from_ref(&owner),
        "the session is told once"
    );

    round(&db, &told, MAIN_TOLD_AFTER_SECONDS).await;
    let main = (
        MAIN.to_owned(),
        format!("[fix-two] slot #{blocking} blocks #{first}, #{second}: no pull request for 3h 0m"),
    );
    assert_eq!(heads(&told), [owner, main]);

    // A restart reads what was told from the slot's events: a fresh notify on the same database hears nothing more.
    let restarted = RecordingNotify::default();
    round(&db, &restarted, MAIN_TOLD_AFTER_SECONDS + 3600.0).await;
    assert_eq!(heads(&restarted), [], "neither is told again");
}

#[tokio::test]
async fn a_dependency_on_a_slot_with_a_pull_request_tells_nobody_and_keeps_its_line() {
    let s = Suite::new();
    let blocking = ordered(
        &s.db(),
        Want {
            slug: "fix-two",
            ..Want::default()
        },
        1.0,
    );
    attached(&s.db(), blocking, REPO, 10, 1.0);
    let held = ready(
        &s.db(),
        Want {
            depends: &[blocking],
            ..Want::default()
        },
        11,
        2.0,
    );
    let db = Mutex::new(s.db());
    let told = RecordingNotify::default();

    round(&db, &told, MAIN_TOLD_AFTER_SECONDS + 3600.0).await;
    assert_eq!(heads(&told), []);
    let board = plan(&lock(&db), KEY, T0 + MAIN_TOLD_AFTER_SECONDS).unwrap();
    assert_eq!(
        waiting(&board, held),
        format!(
            "must land after slot #{blocking} (preparing), which has not merged: its session named it in depends"
        )
    );
    let table = crate::swarm::table::table_json(&lock(&db), KEY, false, T0).unwrap();
    let one = table
        .subjects
        .iter()
        .find(|t| t.ticket.slug == "fix-one")
        .unwrap();
    assert_eq!(
        one.blocked_by,
        [BlockedBy {
            slot: blocking,
            slug: "fix-two".to_owned(),
            reason: "preparing, not merged yet".to_owned(),
        }],
        "the chain still names it, without a no-PR age"
    );
}
