//! A ticket given to another session takes its live merge slots with it: the new session updates and marks them ready,
//! the old one no longer can, a called slot goes on landing, the trains the old session drove for them follow, and the
//! orchestrator is told. Merged and cancelled slots keep their session.

use super::*;
use crate::merge::slots::{HOLDER_MOVED, count_events};
use crate::merge::train::{TrainState, carrying_slot, train_of_id};

const BOB: &str = "Bob";
const OUTPUT: &str = "train/fix-two";

impl Suite {
    /// Bob, a second worker the ticket can go to, reachable by notice.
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
        self.rpc.lock().unwrap().child(BOB).pid = std::process::id();
    }

    /// `subject assign --slug <slug> --session <session>` as the main session.
    fn assign(&self, slug: &str, session: &str) -> Ran {
        self.run_as(
            Some(MAIN),
            &[
                "subject",
                "assign",
                "--project",
                KEY,
                "--slug",
                slug,
                "--session",
                session,
            ],
        )
    }

    fn assign_to(&self, slug: &str, session: &str) -> Ran {
        let ran = self.assign(slug, session);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        ran
    }

    /// Ann's slots #1 and #2 of `fix-one` ordered, slot #3 of `fix-two` ordered on `pending`, and
    /// a train she declared on `branch` carrying #1 and #2: its id.
    fn declared_train(&self, branch: &str, pending: &str) -> i64 {
        let first = self.order("fix-one", &["--areas", "crates/a"]).slot();
        let second = self.order("fix-one", &["--areas", "crates/b"]).slot();
        assert_eq!(self.order("fix-two", &["--branch", pending]).slot(), 3);
        let declared = self.train(
            Some(ANN),
            "declare",
            &[
                "--repo",
                REPO,
                "--branch",
                branch,
                "--slots",
                &first.to_string(),
                "--slots",
                &second.to_string(),
            ],
        );
        assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
        declared.json()["id"].as_i64().unwrap()
    }

    /// The carried slots #1 and #2 attached to #10 and #11 and ready, and train #20 that carries them opened: what slot
    /// #3's attach adopts.
    fn carried_ready_and_train_opened(&self) {
        for (slot, pr, head) in [(1, 10, SHA), (2, 11, HEAD2)] {
            self.pr_body(REPO, pr, "OPEN", "main", head, "Ticket: fix-one\n");
            assert_eq!(self.attach(slot, pr).code, 0);
            assert_eq!(self.update(slot, &["--ready"]).code, 0);
        }
        self.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11\n");
        lock(&self.gh.views)
            .get_mut(&format!("{STORED}#20"))
            .unwrap()["headRefName"] = json!(OUTPUT);
    }

    fn driver_of(&self, id: i64) -> (String, TrainState) {
        let t = train_of_id(&self.db(), KEY, id).unwrap().unwrap();
        (t.driver, t.state)
    }
}

#[test]
fn an_assign_keeps_a_landing_call_and_tells_both_sessions_who_holds_the_slot() {
    let s = Suite::new();
    s.with_bob();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.slot_in_db();
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET state='called', called_ts=?1, expires_ts=?2 WHERE workspace=?3 AND slot_no=1",
            rusqlite::params![T0, T0 + 3600.0, KEY],
        )
        .unwrap();

    assert_eq!(s.assign_to("fix-one", BOB).json()["session"], json!(BOB));

    let slot = s.slot(1);
    assert_eq!(
        (slot.session.as_str(), slot.state.as_str()),
        (BOB, "called"),
        "overlord lands a called slot whoever holds it"
    );
    let told = s.told_to(ORCH);
    assert!(
        told.iter().any(|t| t.contains(
            "Slot #1 of `fix-one` moved from Ann to Bob with its ticket: Bob now updates it and fixes what comes back."
        )),
        "{told:?}"
    );
    let new = s.told(&format!("prompt {BOB} [fix-one] merge slot: #1 "));
    assert!(
        new.iter().any(|t| t.ends_with(
            "Slot #1 of `fix-one` is yours now: it came from Ann with its ticket. You update it and fix what comes \
             back. Review each new head and record the verdict with `merge_review`; overlord marks it ready once \
             the owner review is clean and its ready gate passes, and lands it once called."
        )),
        "{new:?}"
    );
    let old = s.told(&format!("prompt {ANN} [fix-one] merge slot: #1 "));
    assert!(
        old.iter().any(|t| t.ends_with(
            "Slot #1 of `fix-one` moved to Bob with its ticket: Bob now updates it and fixes what comes back, not you."
        )),
        "{old:?}"
    );
}

#[test]
fn an_assign_to_the_tickets_own_session_puts_back_a_slot_left_on_another() {
    let s = Suite::new();
    let slot = s.order("fix-one", &[]).slot();
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET session=?1 WHERE workspace=?2 AND slot_no=?3",
            rusqlite::params![MAIN, KEY, slot],
        )
        .unwrap();

    s.assign_to("fix-one", ANN);

    assert_eq!(s.slot(slot).session, ANN);
    assert_eq!(count_events(&s.db(), KEY, slot, HOLDER_MOVED).unwrap(), 1);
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
    let events: Vec<i64> = [live, cancelled, merged]
        .into_iter()
        .map(|n| count_events(&s.db(), KEY, n, HOLDER_MOVED).unwrap())
        .collect();
    assert_eq!(events, [1, 0, 0]);
    let told = s.told_to(ORCH);
    assert!(
        told.iter().any(|t| t.contains(&format!(
            "Slot #{live} of `fix-one` moved from Ann to Bob with its ticket: Bob now updates it and fixes what comes back."
        ))),
        "{told:?}"
    );
}

#[test]
fn a_train_declared_for_a_moved_slot_follows_it_and_the_new_sessions_attach_adopts_it() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, OUTPUT);

    s.assign_to("fix-two", BOB);

    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Assembling));
    // The carried slots stay with fix-one's session.
    assert_eq!(
        (s.slot(1).session, s.slot(2).session),
        (ANN.to_owned(), ANN.to_owned())
    );
    s.carried_ready_and_train_opened();
    let adopted = s.merge(Some(BOB), "attach", &["--slot", "3", "--pr", "20"]);
    assert_eq!(adopted.code, 0, "{}{}", adopted.out, adopted.err);
    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Live));
    assert_eq!(
        train_of_id(&s.db(), KEY, id).unwrap().unwrap().slot_no,
        Some(3)
    );
}

#[test]
fn a_live_train_whose_own_slot_moved_is_driven_by_the_new_session() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, OUTPUT);
    s.carried_ready_and_train_opened();
    assert_eq!(s.attach(3, 20).code, 0);
    assert_eq!(s.driver_of(id), (ANN.to_owned(), TrainState::Live));

    s.assign_to("fix-two", BOB);

    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Live));
    let told = s.told_to(ORCH);
    assert!(
        told.iter()
            .any(|t| t.contains(&format!("Bob now drives merge train {id} too."))),
        "{told:?}"
    );
    let end = ["--slot", "3", "--note", "split it up"];
    let old = s.train(Some(ANN), "end", &end);
    assert!(
        old.error().contains("is changed by its own session (Bob)"),
        "{}",
        old.out
    );
    let new = s.train(Some(BOB), "end", &end);
    assert_eq!(new.code, 0, "{}{}", new.out, new.err);
}

#[test]
fn of_several_moved_slots_the_one_on_the_train_branch_takes_the_declared_train() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, OUTPUT);
    assert_eq!(
        s.order("fix-two", &["--branch", "feat/fix-two-docs"])
            .slot(),
        4
    );

    s.assign_to("fix-two", BOB);

    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Assembling));
    assert_eq!(
        (s.slot(3).session, s.slot(4).session),
        (BOB.to_owned(), BOB.to_owned())
    );
    let told = s.told_to(ORCH);
    let driving: Vec<&String> = told
        .iter()
        .filter(|t| t.contains(&format!("Bob now drives merge train {id} too.")))
        .collect();
    assert_eq!(driving.len(), 1, "{told:?}");
    assert!(driving[0].contains("Slot #3 of `fix-two`"), "{driving:?}");
    let new = s.told(&format!("prompt {BOB} [fix-two] merge slot: #3 "));
    assert!(
        new.iter()
            .any(|t| t.ends_with(&format!("You now drive merge train {id} too."))),
        "{new:?}"
    );
    let old = s.told(&format!("prompt {ANN} [fix-two] merge slot: #3 "));
    assert!(
        old.iter()
            .any(|t| t.ends_with(&format!("Bob now drives merge train {id} too."))),
        "{old:?}"
    );
}

#[test]
fn reassignment_follows_the_reserved_output_after_a_repository_rename() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, OUTPUT);
    s.db()
        .conn()
        .execute("UPDATE merge_train SET repo='older/repo' WHERE id=?1", [id])
        .unwrap();
    s.assign_to("fix-two", BOB);
    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Assembling));
    let train = train_of_id(&s.db(), KEY, id).unwrap().unwrap();
    assert_eq!(train.repo, STORED);
}

#[test]
fn a_custom_train_output_moves_instead_of_the_conventional_branch_on_its_lane() {
    let s = Suite::new();
    s.with_bob();
    let custom = "train/combined-fixes";
    let id = s.declared_train(custom, OUTPUT);
    let output = s.order("fix-two", &["--branch", custom]).slot();

    s.assign_to("fix-two", BOB);

    assert_eq!(s.driver_of(id), (BOB.to_owned(), TrainState::Assembling));
    let told = s.told_to(ORCH);
    let notice = format!("Bob now drives merge train {id} too.");
    let driving = told
        .iter()
        .filter(|t| t.contains(&notice))
        .collect::<Vec<_>>();
    assert_eq!(driving.len(), 1, "{told:?}");
    assert!(
        driving[0].contains(&format!("Slot #{output} of `fix-two`")),
        "{driving:?}"
    );
}

#[test]
fn of_several_moved_slots_none_on_the_train_branch_none_takes_the_declared_train() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, "feat/fix-two");
    assert_eq!(
        s.order("fix-two", &["--branch", "feat/fix-two-docs"])
            .slot(),
        4
    );

    s.assign_to("fix-two", BOB);

    assert_eq!(
        (s.slot(3).session, s.slot(4).session),
        (BOB.to_owned(), BOB.to_owned())
    );
    assert_eq!(s.driver_of(id), (ANN.to_owned(), TrainState::Assembling));
}

#[test]
fn a_declared_train_stays_with_its_driver_when_it_keeps_another_slot_that_could_carry_it() {
    let s = Suite::new();
    s.with_bob();
    s.order("fix-one", &[]);
    let carried = s.order("fix-one", &[]).slot();
    let mine = s.order("fix-two", &[]).slot();
    let declared = s.train(
        Some(ANN),
        "declare",
        &["--repo", REPO, "--slots", &carried.to_string()],
    );
    assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
    let id = declared.json()["id"].as_i64().unwrap();

    s.assign_to("fix-two", BOB);

    assert_eq!(s.slot(mine).session, BOB);
    assert_eq!(s.driver_of(id), (ANN.to_owned(), TrainState::Assembling));
}

#[test]
fn a_declared_train_stays_with_its_driver_when_the_new_session_declares_one_on_the_base() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, "feat/fix-two");
    let bobs = s.order("fix-one", &[]).slot();
    let declared = s.train(
        Some(MAIN),
        "declare",
        &[
            "--repo",
            REPO,
            "--driver",
            BOB,
            "--slots",
            &bobs.to_string(),
        ],
    );
    assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
    let bob_train = declared.json()["id"].as_i64().unwrap();

    s.assign_to("fix-two", BOB);

    assert_eq!(s.slot(3).session, BOB);
    assert_eq!(s.driver_of(id), (ANN.to_owned(), TrainState::Assembling));
    assert_eq!(
        s.driver_of(bob_train),
        (BOB.to_owned(), TrainState::Assembling)
    );
    let told = s.told_to(ORCH);
    assert!(
        !told.iter().any(|t| t.contains("now drives merge train")),
        "{told:?}"
    );
}

#[test]
fn moving_a_bound_output_to_a_driver_with_a_declaration_rolls_back_the_assignment() {
    let s = Suite::new();
    s.with_bob();
    let id = s.declared_train(OUTPUT, "feat/fix-two");
    let output = s.order("fix-two", &["--branch", OUTPUT]).slot();
    let bobs = s.order("fix-one", &[]).slot();
    let declared = s.train(
        Some(MAIN),
        "declare",
        &[
            "--repo",
            REPO,
            "--driver",
            BOB,
            "--branch",
            "train/bobs-output",
            "--slots",
            &bobs.to_string(),
        ],
    );
    assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);

    let refused = s.assign("fix-two", BOB);

    assert!(
        refused.error().contains("Bob already declares a train"),
        "{}",
        refused.out
    );
    assert_eq!(s.driver_of(id), (ANN.to_owned(), TrainState::Assembling));
    assert_eq!(s.slot(3).session, ANN);
    assert_eq!(s.slot(output).session, ANN);
    assert_eq!(count_events(&s.db(), KEY, output, HOLDER_MOVED).unwrap(), 0);
}

#[test]
fn renaming_the_main_session_to_a_driver_on_the_same_base_ends_its_old_train_and_tells_the_orchestrator()
 {
    let s = Suite::new();
    let mains = s.order("fix-one", &[]).slot();
    let anns = s.order("fix-one", &[]).slot();
    let main_train = s.train(
        Some(MAIN),
        "declare",
        &["--repo", REPO, "--slots", &mains.to_string()],
    );
    assert_eq!(main_train.code, 0, "{}{}", main_train.out, main_train.err);
    let main_train = main_train.json()["id"].as_i64().unwrap();
    let ann_train = s.train(
        Some(ANN),
        "declare",
        &["--repo", REPO, "--slots", &anns.to_string()],
    );
    assert_eq!(ann_train.code, 0, "{}{}", ann_train.out, ann_train.err);
    let ann_train = ann_train.json()["id"].as_i64().unwrap();

    let renamed = s.run_as(Some(MAIN), &["init", "--project", KEY, "--main", ANN]);
    assert_eq!(renamed.code, 0, "{}{}", renamed.out, renamed.err);

    assert_eq!(
        s.driver_of(main_train),
        (MAIN.to_owned(), TrainState::Ended)
    );
    assert_eq!(
        s.driver_of(ann_train),
        (ANN.to_owned(), TrainState::Assembling)
    );
    assert_eq!(
        carrying_slot(&s.db(), KEY, mains).unwrap(),
        None,
        "the ended train no longer carries its slot"
    );
    assert_eq!(s.slot(mains).state.as_str(), "ordered");
    let told = s.told_to(ORCH);
    assert!(
        told.iter().any(|t| t.contains(&format!(
            "The main session {MAIN} is now {ANN}, who already declares a merge train on {STORED} main: {MAIN}'s train \
             {main_train} there could not follow the name, so it ended. Back in the queue on their own heads: #{mains}."
        ))),
        "{told:?}"
    );
    let holder = s.told(&format!("prompt {ANN} [fix-one] merge slot: #{mains} "));
    assert!(
        holder.iter().any(|t| t.ends_with(&format!(
            "was carried by the merge train `{STORED} (assembling)`, which ended: {MAIN} became the main session {ANN}, \
             who already declares a train on {STORED} main.\n\nIt is ordered on its own head; its own readiness gate applies."

        ))),
        "{holder:?}"
    );
}
