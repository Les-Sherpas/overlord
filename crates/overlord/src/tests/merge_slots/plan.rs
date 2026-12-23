//! The order the orchestrator calls slots in (`merge plan`): ready before preparing before ordered, small before large,
//! oldest first, areas that meet kept apart, and what leaves the order with its reason.

use super::*;

use crate::merge::slots::{
    Call, CalledChange, NewOrder, NewSelfReview, Plan, ReviewTool, Settled, Size, SlotState,
    Update, attach, call, cancel, change_called, order, plan, record_self_review, refresh, settle,
    slot_of_no,
};

/// What a test says of a slot it orders: the rest is a medium slot of Ann's on `REPO`'s `main`, for `fix-one` unless `slug`
/// says another ticket.
#[derive(Clone, Copy)]
pub(super) struct Want<'a> {
    pub(super) slug: &'a str,
    pub(super) repo: &'a str,
    pub(super) size: Size,
    pub(super) areas: &'a [&'a str],
    pub(super) depends: &'a [i64],
}

impl Default for Want<'_> {
    fn default() -> Self {
        Want {
            slug: "fix-one",
            repo: REPO,
            size: Size::Medium,
            areas: &[],
            depends: &[],
        }
    }
}

/// A slot ordered at `at` (the seconds after `T0` that give it its place in line).
pub(super) fn ordered(db: &Db, want: Want<'_>, at: f64) -> i64 {
    let areas: Vec<String> = want.areas.iter().map(|a| (*a).to_owned()).collect();
    order(
        db,
        KEY,
        &NewOrder {
            repo: want.repo,
            repo_id: None,
            base: "main",
            default_base: "main",
            slug: want.slug,
            session: ANN,
            branch: "feat/x",
            areas: &areas,
            size: want.size,
            eta_minutes: None,
            depends: want.depends,
            note: None,
        },
        T0 + at,
    )
    .unwrap()
    .slot_no
}

pub(super) fn attached(db: &Db, slot: i64, repo: &str, pr: i64, at: f64) {
    let sha = head(u32::try_from(pr).unwrap());
    let read = crate::merge::facts::HeadOf {
        repo,
        pr,
        base: "main",
        sha: &sha,
    };
    attach(db, KEY, slot, &read, T0 + at).unwrap();
}

/// The slot's holder self-reviews its attached head (clean), then marks the slot ready.
fn made_ready(db: &Db, slot: i64, at: f64) {
    let held = slot_of_no(db, KEY, slot).unwrap().unwrap();
    record_self_review(
        db,
        KEY,
        &held,
        &NewSelfReview {
            sha: &held.head_sha,
            tool: ReviewTool::OmpReview,
            findings: 0,
            summary: "clean",
            session: ANN,
        },
        T0 + at,
    )
    .unwrap();
    refresh(
        db,
        KEY,
        slot,
        &Update {
            ready: true,
            ..Update::default()
        },
        T0 + at,
    )
    .unwrap();
}

/// A slot ordered at `at`, with `pr` attached and its gate green.
pub(super) fn ready(db: &Db, want: Want<'_>, pr: i64, at: f64) -> i64 {
    let slot = ordered(db, want, at);
    attached(db, slot, want.repo, pr, at);
    made_ready(db, slot, at);
    slot
}

/// `plan`'s places as `(slot, position)`, in the order the plan lists them.
fn positions(plan: &Plan) -> Vec<(i64, Option<usize>)> {
    plan.places
        .iter()
        .map(|p| (p.slot_no, p.position))
        .collect()
}

pub(super) fn waiting(plan: &Plan, slot: i64) -> &str {
    &plan
        .places
        .iter()
        .find(|p| p.slot_no == slot)
        .unwrap()
        .waiting
}

#[test]
fn ready_slots_are_called_before_preparing_ones_and_those_before_ordered_ones() {
    let s = Suite::new();
    let db = s.db();
    let only_ordered = ordered(&db, Want::default(), 1.0);
    let preparing = ordered(&db, Want::default(), 2.0);
    attached(&db, preparing, REPO, 11, 2.0);
    let ready_one = ready(&db, Want::default(), 12, 3.0);

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&plan),
        [
            (ready_one, Some(1)),
            (preparing, Some(2)),
            (only_ordered, Some(3))
        ]
    );
    assert_eq!(plan.callable, [ready_one]);
    assert_eq!(waiting(&plan, ready_one), "ready to call");
    assert!(waiting(&plan, preparing).starts_with("needs review: no owner review on 0000000"));
    assert_eq!(waiting(&plan, only_ordered), "no pull request attached yet");
}

#[test]
fn a_legacy_running_review_does_not_hide_the_owners_work() {
    let s = Suite::new();
    let db = s.db();
    let preparing = ordered(&db, Want::default(), 1.0);
    attached(&db, preparing, REPO, 11, 1.0);
    let sha = slot_of_no(&db, KEY, preparing).unwrap().unwrap().head_sha;
    db.conn()
        .execute(
            "INSERT INTO merge_head_reviews (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts)
             VALUES (?1, lower(?2), 11, ?3, ?4, 'running', ?5, ?5)",
            rusqlite::params![KEY, REPO, sha, preparing, T0 - 180.0],
        )
        .unwrap();
    assert!(
        waiting(&plan(&db, KEY, T0).unwrap(), preparing)
            .starts_with("needs review: no owner review on 0000000")
    );
}

#[test]
fn a_small_slot_goes_before_a_large_one_and_the_oldest_first_among_equals() {
    let s = Suite::new();
    let db = s.db();
    let large = ready(
        &db,
        Want {
            size: Size::Large,
            ..Want::default()
        },
        10,
        1.0,
    );
    let medium = ready(&db, Want::default(), 11, 2.0);
    let small_late = ready(
        &db,
        Want {
            size: Size::Small,
            ..Want::default()
        },
        12,
        4.0,
    );
    let small_early = ready(
        &db,
        Want {
            size: Size::Small,
            ..Want::default()
        },
        13,
        3.0,
    );

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&plan),
        [
            (small_early, Some(1)),
            (small_late, Some(2)),
            (medium, Some(3)),
            (large, Some(4))
        ]
    );
    assert_eq!(plan.callable, [small_early, small_late, medium, large]);
}

#[test]
fn a_ready_slot_whose_areas_meet_an_earlier_one_waits_behind_it() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/merge"],
            ..Want::default()
        },
        10,
        1.0,
    );
    let inside = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/merge/slots.rs"],
            ..Want::default()
        },
        11,
        2.0,
    );
    let only_a_prefix = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/merge-tools"],
            ..Want::default()
        },
        12,
        3.0,
    );
    let elsewhere = ready(
        &db,
        Want {
            areas: &["web"],
            ..Want::default()
        },
        13,
        4.0,
    );

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&plan),
        [
            (first, Some(1)),
            (inside, Some(2)),
            (only_a_prefix, Some(3)),
            (elsewhere, Some(4))
        ]
    );
    assert_eq!(plan.callable, [first, only_a_prefix, elsewhere]);
    assert_eq!(
        waiting(&plan, inside),
        "after slot #1: both say they touch crates/overlord/src/merge"
    );
}

#[test]
fn a_ready_slot_whose_areas_meet_a_called_one_waits_behind_it() {
    let s = Suite::new();
    let db = s.db();
    let big = ready(
        &db,
        Want {
            size: Size::Large,
            areas: &["crates/overlord"],
            ..Want::default()
        },
        10,
        1.0,
    );
    let small = ready(
        &db,
        Want {
            size: Size::Small,
            areas: &["crates/overlord/src/cli"],
            ..Want::default()
        },
        11,
        2.0,
    );
    let other = ready(
        &db,
        Want {
            areas: &["docs"],
            ..Want::default()
        },
        12,
        3.0,
    );
    // `big` goes after `small` while both are ready, as their areas meet: only `small` and `other` are called first.
    assert_eq!(plan(&db, KEY, T0).unwrap().callable, [small, other]);
    called(&db, small, 11, 6.0);

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&plan),
        [(small, Some(1)), (other, Some(2)), (big, Some(3))]
    );
    assert_eq!(waiting(&plan, small), "called");
    assert_eq!(
        waiting(&plan, big),
        "after slot #2: both say they touch crates/overlord/src/cli"
    );
    assert!(!plan.callable.contains(&big), "{:?}", plan.callable);
    // A slot whose areas meet no placed one is callable beside the call in flight: `merge call` checks their files.
    assert_eq!(plan.callable, [other]);
    assert_eq!(waiting(&plan, other), "ready to call");
}

/// What `pr`'s head changes, as overlordd would have read it off GitHub.
fn reads(db: &Db, pr: i64, files: &[&str]) {
    crate::merge::facts::save_head_facts(
        db,
        KEY,
        REPO,
        pr,
        &head(u32::try_from(pr).unwrap()),
        &crate::merge::facts::HeadFacts {
            patch_id: format!("patch-{pr}"),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            changed_lines: 3,
        },
        T0,
    )
    .unwrap();
}

#[test]
fn ready_slots_whose_areas_meet_but_whose_files_differ_are_callable_side_by_side() {
    let s = Suite::new();
    let db = s.db();
    // 2026-12-13: a slot declaring `crates` froze every ready slot though it shared only `openapi.json` with them.
    let wide = ready(
        &db,
        Want {
            areas: &["crates"],
            ..Want::default()
        },
        10,
        1.0,
    );
    reads(
        &db,
        10,
        &["crates/overlord/src/api/routes.rs", "openapi.json"],
    );
    let narrow = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/cli"],
            ..Want::default()
        },
        11,
        2.0,
    );
    reads(&db, 11, &["crates/overlord/src/cli/tree.rs"]);

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(plan.callable, [wide, narrow]);
    assert_eq!(waiting(&plan, narrow), "ready to call");
}

#[test]
fn ready_slots_whose_files_meet_wait_behind_each_other_whatever_their_areas() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/api"],
            ..Want::default()
        },
        10,
        1.0,
    );
    reads(
        &db,
        10,
        &["crates/overlord/src/api/routes.rs", "openapi.json"],
    );
    let second = ready(
        &db,
        Want {
            areas: &["web"],
            ..Want::default()
        },
        11,
        2.0,
    );
    reads(&db, 11, &["web/src/api.ts", "openapi.json"]);

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(plan.callable, [first]);
    assert_eq!(
        waiting(&plan, second),
        "after slot #1: both change openapi.json"
    );
}

#[test]
fn a_ready_slot_whose_files_are_not_read_yet_is_kept_apart_by_its_areas() {
    let s = Suite::new();
    let db = s.db();
    let read = ready(
        &db,
        Want {
            areas: &["crates/overlord"],
            ..Want::default()
        },
        10,
        1.0,
    );
    reads(&db, 10, &["crates/overlord/src/lib.rs"]);
    // Its head was never read: only what its session declared can tell it apart.
    let unread = ready(
        &db,
        Want {
            areas: &["crates/overlord/src/cli"],
            ..Want::default()
        },
        11,
        2.0,
    );
    let unread_apart = ready(
        &db,
        Want {
            areas: &["docs"],
            ..Want::default()
        },
        12,
        3.0,
    );

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(plan.callable, [read, unread_apart]);
    assert_eq!(
        waiting(&plan, unread),
        "after slot #1: both say they touch crates/overlord"
    );
}

#[test]
fn a_slot_without_a_pull_request_never_holds_back_a_ready_one_whose_areas_meet_its_own() {
    let s = Suite::new();
    let db = s.db();
    // Ordered first and large, its areas cover the ready slot's: it has no pull request, so it waits for nothing.
    let idle = ordered(
        &db,
        Want {
            size: Size::Large,
            areas: &["crates/overlord"],
            ..Want::default()
        },
        1.0,
    );
    let ready_one = ready(
        &db,
        Want {
            size: Size::Small,
            areas: &["crates/overlord/src/prompts"],
            ..Want::default()
        },
        11,
        2.0,
    );

    let before = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&before), [(ready_one, Some(1)), (idle, Some(2))]);
    assert_eq!(before.callable, [ready_one]);
    assert_eq!(
        waiting(&before, ready_one),
        format!(
            "ready to call: slot #{idle} says it touches crates/overlord too but holds no pull request yet, so it \
             never holds this one back"
        )
    );
    assert_eq!(waiting(&before, idle), "no pull request attached yet");
    called(&db, ready_one, 11, 4.0);

    // Attached, the same slot is a preparing one: still no hold on the called slot, and it waits behind it once ready.
    attached(&db, idle, REPO, 10, 5.0);
    let preparing = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&preparing),
        [(ready_one, Some(1)), (idle, Some(2))]
    );
    assert_eq!(waiting(&preparing, ready_one), "called");
}

#[test]
fn slots_with_pull_requests_are_ordered_by_state_then_size_then_age_whatever_their_areas() {
    let s = Suite::new();
    let db = s.db();
    let preparing = ordered(
        &db,
        Want {
            size: Size::Small,
            areas: &["crates/overlord"],
            ..Want::default()
        },
        1.0,
    );
    attached(&db, preparing, REPO, 10, 1.0);
    let ready_large = ready(
        &db,
        Want {
            size: Size::Large,
            areas: &["crates/overlord/src/merge"],
            ..Want::default()
        },
        11,
        2.0,
    );
    let ready_small = ready(
        &db,
        Want {
            size: Size::Small,
            areas: &["crates/overlord/src/merge/slots.rs"],
            ..Want::default()
        },
        12,
        3.0,
    );

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&plan),
        [
            (ready_small, Some(1)),
            (ready_large, Some(2)),
            (preparing, Some(3))
        ]
    );
    assert_eq!(plan.callable, [ready_small]);
    assert_eq!(
        waiting(&plan, ready_large),
        "after slot #3: both say they touch crates/overlord/src/merge/slots.rs"
    );
}

#[test]
fn a_dependency_the_session_named_still_holds_a_ready_slot_back_even_on_a_slot_without_a_pull_request()
 {
    let s = Suite::new();
    let db = s.db();
    let idle = ordered(&db, Want::default(), 1.0);
    let ready_one = ready(
        &db,
        Want {
            depends: &[idle],
            ..Want::default()
        },
        11,
        2.0,
    );

    let plan = plan(&db, KEY, T0 + 1.0 + 4800.0).unwrap();
    assert!(plan.callable.is_empty(), "{:?}", plan.callable);
    assert_eq!(
        waiting(&plan, ready_one),
        "waiting on slot #1: its session has opened no PR for 1h 20m",
        "the slot it waits on has no pull request: the line names it and how long it has had none"
    );
}

fn dependency_edit(depends: Vec<i64>) -> Update {
    Update {
        depends: Some(depends),
        ..Update::default()
    }
}

#[test]
fn an_edit_that_closes_a_slot_cycle_names_the_path_and_leaves_existing_edits_untouched() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    let second = ordered(
        &db,
        Want {
            depends: &[first],
            ..Want::default()
        },
        2.0,
    );
    let third = ordered(
        &db,
        Want {
            depends: &[second],
            ..Want::default()
        },
        3.0,
    );
    let before = slot_of_no(&db, KEY, first).unwrap().unwrap();
    let edit = Update {
        note: Some("do not leave this note".to_owned()),
        ..dependency_edit(vec![third])
    };

    let refusal = refresh(&db, KEY, first, &edit, T0 + 4.0).unwrap_err();
    assert!(
        refusal
            .message()
            .contains(&format!("#{first} → #{third} → #{second} → #{first}")),
        "{refusal}"
    );
    assert_eq!(slot_of_no(&db, KEY, first).unwrap(), Some(before));
    let refusal = refresh(&db, KEY, first, &dependency_edit(vec![first]), T0 + 4.0).unwrap_err();
    assert!(
        refusal.message().contains(&format!("#{first} → #{first}")),
        "{refusal}"
    );
}

#[test]
fn dependencies_that_loop_back_name_the_causing_edge_and_waiving_it_frees_the_legacy_cycle() {
    let s = Suite::new();
    let db = s.db();
    let earlier = ordered(&db, Want::default(), 0.0);
    let first = ready(&db, Want::default(), 10, 1.0);
    let second = ready(
        &db,
        Want {
            depends: &[first],
            ..Want::default()
        },
        11,
        2.0,
    );
    // An older binary allowed the back-edge, after a separate earlier dependency.
    db.conn()
        .execute(
            "UPDATE merge_slot SET depends=json_array(?3, ?4) WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, first, earlier, second],
        )
        .unwrap();

    let stuck = plan(&db, KEY, T0).unwrap();
    assert_eq!(stuck.callable, Vec::<i64>::new());
    for (slot, other) in [(first, second), (second, first)] {
        let line = waiting(&stuck, slot);
        assert!(
            line.contains(&format!("#{slot} → #{other} → #{slot}")),
            "{line}"
        );
        let after = stuck
            .places
            .iter()
            .find(|p| p.slot_no == slot)
            .unwrap()
            .after
            .as_ref()
            .unwrap();
        assert_eq!(after.slot, other);
    }

    let edit = Update {
        note: Some("legacy still editable".to_owned()),
        ..dependency_edit(vec![second, earlier])
    };
    refresh(&db, KEY, first, &edit, T0 + 3.0).unwrap();
    let (freed, dropped) =
        crate::merge::slots::waive(&db, KEY, first, Some(second), "cycle", T0 + 4.0).unwrap();
    assert_eq!((freed.depends, dropped), (vec![earlier], vec![second]));
    cancel(&db, KEY, earlier, None, T0 + 5.0).unwrap();
    let after = plan(&db, KEY, T0).unwrap();
    assert_eq!(after.callable, [first]);
    assert_eq!(
        waiting(&after, second),
        format!(
            "must land after slot #{first} (ready), which has not merged: its session named it in depends"
        )
    );
}

#[test]
fn opposite_slot_dependency_edits_on_separate_handles_cannot_both_commit() {
    let s = Suite::new();
    let db = s.db();
    let first = ordered(&db, Want::default(), 1.0);
    let second = ordered(&db, Want::default(), 2.0);
    let gate = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let workers = [(first, second), (second, first)].map(|(slot, target)| {
            let db = s.db();
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                refresh(&db, KEY, slot, &dependency_edit(vec![target]), T0 + 3.0)
            })
        });
        workers.map(|worker| worker.join().unwrap())
    });
    let present = [first, second].map(|slot| slot_of_no(&db, KEY, slot).unwrap().unwrap().depends);
    match results {
        [Ok(_), Err(refused)] => {
            assert_eq!(present, [vec![second], vec![]]);
            assert!(
                refused
                    .message()
                    .contains(&format!("#{second} → #{first} → #{second}")),
                "{refused}"
            );
        }
        [Err(refused), Ok(_)] => {
            assert_eq!(present, [vec![], vec![first]]);
            assert!(
                refused
                    .message()
                    .contains(&format!("#{first} → #{second} → #{first}")),
                "{refused}"
            );
        }
        unexpected => panic!("expected exactly one accepted edit: {unexpected:?}"),
    }
}

#[test]
fn deleting_the_highest_slot_does_not_rebind_a_dependency_and_waiving_restores_the_call() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    let last = ordered(
        &db,
        Want {
            slug: "fix-two",
            ..Want::default()
        },
        2.0,
    );
    refresh(&db, KEY, first, &dependency_edit(vec![last]), T0 + 3.0).unwrap();
    crate::store::tickets::remove_deallocating(&db, KEY, "fix-two", T0 + 4.0).unwrap();

    let next = ordered(&db, Want::default(), 5.0);
    assert_eq!(next, last + 1);
    let blocked = plan(&db, KEY, T0 + 6.0).unwrap();
    assert_eq!(blocked.callable, Vec::<i64>::new());
    let line = waiting(&blocked, first);
    assert!(
        line.contains(&format!("slot #{last}, which this workspace no longer has"))
            && line.contains("merge waive"),
        "{line}"
    );
    let call_first = Call {
        slot_no: first,
        caller: ORCH,
        current_head: &head(10),
        depends: false,
        ttl_minutes: 30,
    };
    let refused = call(&db, KEY, &call_first, T0 + 6.0).unwrap_err();
    assert!(refused.message().contains("no longer has"), "{refused}");
    crate::merge::slots::waive(&db, KEY, first, Some(last), "slot removed", T0 + 7.0).unwrap();
    assert_eq!(plan(&db, KEY, T0 + 8.0).unwrap().callable, [first]);
    assert_eq!(
        call(&db, KEY, &call_first, T0 + 8.0).unwrap().state,
        SlotState::Called
    );
}

#[test]
fn an_in_flight_call_breaks_the_wait_loop_until_a_refresh_would_reactivate_it() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    called(&db, first, 10, 2.0);
    let second = ready(
        &db,
        Want {
            depends: &[first],
            ..Want::default()
        },
        11,
        3.0,
    );
    // Historical slot metadata can still contain a dependency whose condition no longer holds, even
    // though this call already passed admission.
    db.conn()
        .execute(
            "UPDATE merge_slot SET depends=json_array(?3) WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, first, second],
        )
        .unwrap();
    let inflight = plan(&db, KEY, T0 + 4.0).unwrap();
    assert_eq!(waiting(&inflight, first), "called");
    assert_eq!(
        waiting(&inflight, second),
        format!(
            "must land after slot #{first} (called), which has not merged: its session named it in depends"
        )
    );

    let mut update = Update {
        head: Some(head(12)),
        ..Update::default()
    };
    let refused = refresh(&db, KEY, first, &update, T0 + 5.0).unwrap_err();
    assert!(
        refused
            .message()
            .contains(&format!("#{first} → #{second} → #{first}")),
        "{refused}"
    );
    let kept = slot_of_no(&db, KEY, first).unwrap().unwrap();
    assert_eq!((kept.state, kept.head_sha), (SlotState::Called, head(10)));

    update.depends = Some(vec![]);
    let released = refresh(&db, KEY, first, &update, T0 + 6.0).unwrap();
    assert_eq!(
        (released.state, released.head_sha),
        (SlotState::Preparing, head(12))
    );
}

#[test]
fn existing_terminal_dependencies_allow_both_the_plan_and_call() {
    for merged in [false, true] {
        let s = Suite::new();
        let db = s.db();
        let prior = ready(&db, Want::default(), 10, 1.0);
        let waiter = ready(
            &db,
            Want {
                depends: &[prior],
                ..Want::default()
            },
            11,
            2.0,
        );
        if merged {
            called(&db, prior, 10, 3.0);
            let held = slot_of_no(&db, KEY, prior).unwrap().unwrap();
            assert!(settle(&db, KEY, &held, &Settled::Merged { called: true }, T0 + 4.0).unwrap());
        } else {
            cancel(&db, KEY, prior, None, T0 + 4.0).unwrap();
        }
        assert_eq!(plan(&db, KEY, T0 + 5.0).unwrap().callable, [waiter]);
        called(&db, waiter, 11, 5.0);
    }
}

#[test]
fn expiry_and_failed_calls_expose_dormant_cycles_without_preventing_recovery() {
    for expired in [true, false] {
        let s = Suite::new();
        let db = s.db();
        let first = ready(&db, Want::default(), 10, 1.0);
        called(&db, first, 10, 2.0);
        let second = ready(
            &db,
            Want {
                depends: &[first],
                ..Want::default()
            },
            11,
            3.0,
        );
        // Recorded by a previous binary; the called slot cannot edit its waits now.
        db.conn()
            .execute(
                "UPDATE merge_slot SET depends=json_array(?3) WHERE workspace=?1 AND slot_no=?2",
                rusqlite::params![KEY, first, second],
            )
            .unwrap();
        let read = crate::merge::facts::HeadOf {
            repo: REPO,
            pr: 10,
            base: "main",
            sha: &head(12),
        };
        let refused = attach(&db, KEY, first, &read, T0 + 5.0).unwrap_err();
        assert!(refused.message().contains("is called"), "{refused}");

        let held = slot_of_no(&db, KEY, first).unwrap().unwrap();
        if expired {
            assert!(settle(&db, KEY, &held, &Settled::Expired, T0 + 1900.0).unwrap());
        } else {
            assert!(
                change_called(
                    &db,
                    &held,
                    CalledChange::Blocked {
                        note: "call stopped"
                    },
                    T0 + 1900.0
                )
                .unwrap()
            );
        }
        let stuck = plan(&db, KEY, T0 + 1901.0).unwrap();
        assert_eq!(stuck.callable, Vec::<i64>::new());
        assert!(waiting(&stuck, first).contains(&format!("#{first} → #{second} → #{first}")));
        let refused = call(
            &db,
            KEY,
            &Call {
                slot_no: second,
                caller: ORCH,
                current_head: &head(11),
                depends: false,
                ttl_minutes: 30,
            },
            T0 + 1901.0,
        )
        .unwrap_err();
        assert!(
            refused
                .message()
                .contains(&format!("must land after slot #{first}")),
            "{refused}"
        );
        crate::merge::slots::waive(&db, KEY, first, Some(second), "call ended", T0 + 1902.0)
            .unwrap();
        if expired {
            made_ready(&db, first, 1903.0);
        }
        assert_eq!(plan(&db, KEY, T0 + 1904.0).unwrap().callable, [first]);
        called(&db, first, 10, 1904.0);
    }
}

/// The orchestrator's call of `slot` (holding `pr`) for half an hour; what each of them changes was read.
fn called(db: &Db, slot: i64, pr: i64, at: f64) {
    let sha = head(u32::try_from(pr).unwrap());
    crate::merge::facts::save_head_facts(
        db,
        KEY,
        REPO,
        pr,
        &sha,
        &crate::merge::facts::HeadFacts {
            patch_id: format!("patch-{pr}"),
            files: vec![format!("file-{pr}.rs")],
            changed_lines: 3,
        },
        T0,
    )
    .unwrap();
    call(
        db,
        KEY,
        &Call {
            slot_no: slot,
            caller: ORCH,
            current_head: &sha,
            depends: false,
            ttl_minutes: 30,
        },
        T0 + at,
    )
    .unwrap();
}

#[test]
fn called_slots_keep_the_order_they_were_called_in_whatever_their_size() {
    let s = Suite::new();
    let db = s.db();
    let large = ready(
        &db,
        Want {
            size: Size::Large,
            ..Want::default()
        },
        10,
        1.0,
    );
    let small = ready(
        &db,
        Want {
            size: Size::Small,
            ..Want::default()
        },
        11,
        2.0,
    );
    called(&db, large, 10, 4.0);
    called(&db, small, 11, 5.0);

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&plan), [(large, Some(1)), (small, Some(2))]);
    assert!(plan.callable.is_empty(), "{:?}", plan.callable);
}

#[test]
fn a_slot_with_an_unmet_dependency_is_out_of_the_order_with_its_reason_until_that_slot_merges() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    let second = ready(
        &db,
        Want {
            depends: &[first],
            ..Want::default()
        },
        11,
        2.0,
    );
    let third = ready(
        &db,
        Want {
            depends: &[second],
            ..Want::default()
        },
        12,
        3.0,
    );

    let before = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&before),
        [(first, Some(1)), (second, None), (third, None)]
    );
    assert_eq!(before.callable, [first]);
    assert_eq!(
        waiting(&before, second),
        "must land after slot #1 (ready), which has not merged: its session named it in depends"
    );
    assert_eq!(
        waiting(&before, third),
        "must land after slot #2 (ready), which has not merged: its session named it in depends"
    );

    let live = slot_of_no(&db, KEY, first).unwrap().unwrap();
    assert!(
        settle(
            &db,
            KEY,
            &live,
            &Settled::Merged { called: false },
            T0 + 10.0
        )
        .unwrap()
    );
    let after = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&after), [(second, Some(1)), (third, None)]);
    assert_eq!(after.callable, [second]);

    // A cancelled dependency no longer holds anything back.
    cancel(&db, KEY, second, None, T0 + 11.0).unwrap();
    let cancelled = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&cancelled), [(third, Some(1))]);
    assert_eq!(cancelled.callable, [third]);
}

#[test]
fn auto_merge_no_keeps_ready_slots_out_of_the_order_and_ask_lists_them_callable_awaiting_the_user()
{
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    let deploying = ready(
        &db,
        Want {
            repo: "acme/dotfiles",
            ..Want::default()
        },
        11,
        2.0,
    );

    crate::store::stored::store_value(&db, KEY, "merge.auto-merge", "no", T0).unwrap();
    let held = plan(&db, KEY, T0).unwrap();
    // The plan lists repositories by their stored slug (lowercased, step 95), so `acme/dotfiles` comes first.
    assert_eq!(positions(&held), [(deploying, None), (first, None)]);
    assert_eq!(held.callable, Vec::<i64>::new());
    assert_eq!(
        waiting(&held, deploying),
        "merge.auto-merge is no: the user sets it to yes or ask (a merge there deploys); tell the main session \
         once, naming the slots that wait"
    );

    crate::store::stored::store_value(&db, KEY, "merge.auto-merge", "ask", T0).unwrap();
    let asked = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&asked), [(deploying, Some(1)), (first, Some(1))]);
    assert_eq!(
        waiting(&asked, deploying),
        "ready; merge.auto-merge is ask: the orchestrator asks the user first (a merge there deploys)"
    );
    crate::merge::slots::approve(&db, KEY, first, T0 + 5.0).unwrap();
    assert_eq!(
        waiting(&plan(&db, KEY, T0).unwrap(), first),
        "ready to call"
    );
}

#[test]
fn deploys_ask_lists_both_callable_and_only_the_slot_of_a_repo_that_deploys_awaits_the_user() {
    let s = Suite::new();
    let db = s.db();
    let first = ready(&db, Want::default(), 10, 1.0);
    let deploying = ready(
        &db,
        Want {
            repo: "acme/dotfiles",
            ..Want::default()
        },
        11,
        2.0,
    );
    crate::store::stored::store_value(&db, KEY, "merge.auto-merge", "deploys-ask", T0).unwrap();
    let planned = plan(&db, KEY, T0).unwrap();
    assert_eq!(
        positions(&planned),
        [(deploying, Some(1)), (first, Some(1))]
    );
    assert_eq!(
        waiting(&planned, deploying),
        "ready; merge.auto-merge is deploys-ask and merge.deploys lists its repository: the orchestrator asks the \
         user first (a merge there deploys)"
    );
    assert_eq!(waiting(&planned, first), "ready to call");
}

#[test]
fn a_slot_riding_a_train_is_out_of_the_order_and_the_train_s_own_slot_is_in_it() {
    let s = Suite::new();
    let db = s.db();
    let carried = ready(&db, Want::default(), 10, 1.0);
    let train_slot = ready(&db, Want::default(), 20, 2.0);
    crate::merge::train::declare_train(
        &db,
        KEY,
        &crate::merge::train::NewTrain {
            repo: REPO,
            repo_id: 42,
            base: "main",
            driver: ANN,
            branch: Some("train/fix"),
            slots: &[carried],
            note: None,
        },
        T0 + 3.0,
    )
    .unwrap();
    let train = slot_of_no(&db, KEY, train_slot).unwrap().unwrap();
    // This fixture creates slots directly rather than going through GitHub attachment.
    let train = Slot {
        session: ANN.to_owned(),
        ..train
    };
    db.conn()
        .execute(
            "UPDATE merge_slot SET session=?1 WHERE workspace=?2 AND slot_no=?3",
            rusqlite::params![ANN, KEY, train_slot],
        )
        .unwrap();
    db.conn().execute(
        "INSERT INTO merge_event (workspace,slot_no,ts,kind,detail) VALUES (?1,?2,?3,'merge-pr-destination','id:42')",
        rusqlite::params![KEY, train_slot, T0],
    ).unwrap();
    crate::merge::train::bind_attached_output_in(
        &db,
        &train,
        Some(42),
        "train/fix",
        false,
        T0 + 4.0,
    )
    .unwrap();
    // An explicit back-edge in older rows is not a waiting witness for the two slots this train lands together.
    for (a, b) in [(train_slot, carried), (carried, train_slot)] {
        db.conn()
            .execute(
                "UPDATE merge_slot SET depends=json_array(?3) WHERE workspace=?1 AND slot_no=?2",
                rusqlite::params![KEY, a, b],
            )
            .unwrap();
    }

    let plan = plan(&db, KEY, T0).unwrap();
    assert_eq!(positions(&plan), [(train_slot, Some(1)), (carried, None)]);
    assert_eq!(plan.callable, [train_slot]);
    assert_eq!(
        waiting(&plan, carried),
        "rides a merge train: the train's own slot is called"
    );
    assert_eq!(
        plan.places
            .iter()
            .find(|p| p.slot_no == carried)
            .map(|p| p.state.as_str()),
        Some(SlotState::Ready.as_str())
    );
}

#[test]
fn merge_plan_prints_the_call_order_and_what_each_slot_waits_for() {
    let s = Suite::new();
    let ready_slot = s.ready(
        "fix-one",
        10,
        SHA,
        &["--areas", "crates/overlord/src/merge"],
    );
    let ordered_slot = s
        .order(
            "fix-two",
            &["--areas", "crates/overlord/src/cli", "--size", "large"],
        )
        .slot();

    let json = s
        .run_as(None, &["merge", "plan", "--project", KEY, "--json"])
        .json();
    assert_eq!(json["callable"], json!([ready_slot]));
    let places = json["places"].as_array().unwrap();
    assert_eq!(places.len(), 2);
    assert_eq!(
        (
            &places[0]["slot"],
            &places[0]["state"],
            &places[0]["position"],
            &places[0]["waiting"],
            &places[0]["pr"],
        ),
        (
            &json!(ready_slot),
            &json!("ready"),
            &json!(1),
            &json!("ready to call"),
            &json!(10)
        )
    );
    assert_eq!(
        (
            &places[1]["slot"],
            &places[1]["state"],
            &places[1]["position"],
            &places[1]["waiting"],
            &places[1]["pr"],
            &places[1]["areas"],
            &places[1]["size"],
        ),
        (
            &json!(ordered_slot),
            &json!("ordered"),
            &json!(2),
            &json!("no pull request attached yet"),
            &Value::Null,
            &json!(["crates/overlord/src/cli"]),
            &json!("large")
        )
    );
    let text = s.run_as(None, &["merge", "plan", "--project", KEY]);
    assert_eq!(text.code, 0, "{}", text.err);
    assert_eq!(
        text.out.trim_end(),
        format!(
            "{STORED}#main\n  [1] #1  ready · medium · ready to call\n  [2] #2 (ordered) ordered · large · no pull \
             request attached yet\n\ncall next: #1"
        )
    );
}
