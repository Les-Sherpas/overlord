//! A merge train formed from slots: declared before any pull request exists, adopted by its driver's own slot, called
//! once, and marking every slot it carried merged.

use super::*;

use crate::merge::slots::{Settled, count_events, settle};
use crate::merge::train::{
    TrainState, active_members, carried_merged, end_member, landed_of_slot, merged_in,
    merged_in_train_commits, train_of_id,
};

impl Suite {
    /// Ann's slots #1 and #2 ordered (`fix-one`, no pull request yet) and a train declared on the lane carrying both:
    /// its id.
    fn declared_from_ordered_slots(&self) -> i64 {
        let first = self.order("fix-one", &["--areas", "crates/a"]).slot();
        let second = self.order("fix-one", &["--areas", "crates/b"]).slot();
        let declared = self.train(
            Some(ANN),
            "declare",
            &[
                "--repo",
                REPO,
                "--slots",
                &first.to_string(),
                "--slots",
                &second.to_string(),
                "--note",
                "one stack for the crates",
                "--branch",
                "train/fix-two",
            ],
        );
        assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
        declared.json()["id"].as_i64().unwrap()
    }

    /// The carried slots' pull requests #10 and #11 attached and ready, then the driver's slot #3 attached to train
    /// #20, which names them: that slot's number.
    fn train_slot_adopting_the_declaration(&self) -> i64 {
        for (slot, pr, head) in [(1, 10, SHA), (2, 11, HEAD2)] {
            self.pr_body(REPO, pr, "OPEN", "main", head, "Ticket: fix-one\n");
            assert_eq!(self.attach(slot, pr).code, 0);
            assert_eq!(self.update(slot, &["--ready"]).code, 0);
        }
        self.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11\n");
        lock(&self.gh.views)
            .get_mut(&format!("{STORED}#20"))
            .unwrap()["headRefName"] = json!("train/fix-two");
        let train_slot = self.order("fix-two", &["--branch", "train/fix-two"]).slot();
        let adopted = self.attach(train_slot, 20);
        assert_eq!(adopted.code, 0, "{}{}", adopted.out, adopted.err);
        train_slot
    }
}

#[test]
fn a_train_is_declared_from_ordered_slots_and_its_drivers_attach_of_a_carries_pull_request_adopts_it()
 {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();

    // No pull request exists yet: the train is a declaration, its slots are still only ordered, and none is called.
    let board = s.board();
    assert_eq!(
        board
            .iter()
            .map(|b| (
                &b["state"],
                &b["train"],
                &b["train_state"],
                &b["carried_by"]
            ))
            .collect::<Vec<_>>(),
        [
            (
                &json!("ordered"),
                &json!(id),
                &json!("assembling"),
                &Value::Null
            ),
            (
                &json!("ordered"),
                &json!(id),
                &json!("assembling"),
                &Value::Null
            )
        ]
    );
    let called = s.call(1);
    assert!(
        called
            .error()
            .starts_with("slot #1 holds no pull request yet"),
        "{}",
        called.out
    );
    // The carried slots' sessions are told, and the orchestrator hears of the declaration.
    let told = s.told_to(ANN).join("\n");
    assert!(
        told.contains(&format!(
            "slot #1 (`{STORED} (ordered)`) is carried by the merge train `{STORED} (assembling)` ({ANN})"
        )),
        "{told}"
    );
    let orchestrator = s.told_to(ORCH).join("\n");
    assert!(
        orchestrator.contains(&format!(
            "{ANN} declared the merge train `{STORED} (assembling)` on {REPO} main: it carries #1, #2 and has no pull \
             request yet."

        )),
        "{orchestrator}"
    );

    // The carried slots get their pull requests and are marked ready while their train is still a declaration.
    let train_slot = s.train_slot_adopting_the_declaration();
    assert_eq!(
        s.board()
            .iter()
            .map(|b| (
                &b["slot"],
                &b["state"],
                &b["train"],
                &b["train_state"],
                &b["carried_by"]
            ))
            .collect::<Vec<_>>(),
        [
            (
                &json!(1),
                &json!("ready"),
                &json!(id),
                &json!("live"),
                &json!(20)
            ),
            (
                &json!(2),
                &json!("ready"),
                &json!(id),
                &json!("live"),
                &json!(20)
            ),
            (
                &json!(3),
                &json!("preparing"),
                &Value::Null,
                &Value::Null,
                &Value::Null
            ),
        ]
    );
    let adopted = train_of_id(&s.db(), KEY, id).unwrap().unwrap();
    assert_eq!(
        (
            adopted.state,
            adopted.train_pr,
            adopted.slot_no,
            adopted.driver.as_str()
        ),
        (TrainState::Live, Some(20), Some(train_slot), ANN),
        "the declared train is the one the pull request attached to, not a second one"
    );
    let carries = s.board()[2]["carries"].clone();
    assert_eq!(carries, json!([10, 11]));
    // Only the train's own slot is called, once its gate is green and its head self-reviewed.
    assert_eq!(s.update(train_slot, &["--ready"]).code, 0);
    assert!(s.call(1).error().contains("rides a merge train"));
    let called = s.call(train_slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}

#[test]
fn when_a_train_merges_every_slot_it_carried_is_merged_in_train_with_the_commit_that_landed_it() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let train_slot = s.train_slot_adopting_the_declaration();
    assert_eq!(s.update(train_slot, &["--ready"]).code, 0);
    assert_eq!(s.call(train_slot).code, 0);

    // GitHub shows the train's pull request merged as commit `c0ffee`: the pass settles the train, then what it carried.
    let db = s.db();
    let live = slot_of_no(&db, KEY, train_slot).unwrap().unwrap();
    let now = T0 + 900.0;
    assert!(settle(&db, KEY, &live, &Settled::Merged { called: true }, now).unwrap());
    merged_in(&db, KEY, &live, now).unwrap();
    for member in active_members(&db, KEY).unwrap() {
        carried_merged(&db, KEY, &member, "c0ffee", now).unwrap();
        end_member(&db, KEY, &member, "merged", now).unwrap();
    }

    for slot in [1, 2] {
        let carried = slot_of_no(&db, KEY, slot).unwrap().unwrap();
        assert_eq!(carried.state.as_str(), "merged", "slot #{slot}");
        assert_eq!(
            carried.note.as_deref(),
            Some(format!("merged in {STORED}#20").as_str())
        );
        assert_eq!(count_events(&db, KEY, slot, "merged-in-train").unwrap(), 1);
        let landed = landed_of_slot(&db, KEY, slot).unwrap().unwrap();
        assert_eq!((landed.0, landed.1.as_str()), (Some(20), "c0ffee"));
    }
    assert_eq!(
        train_of_id(&db, KEY, id).unwrap().unwrap().state,
        TrainState::Merged
    );
    assert_eq!(active_members(&db, KEY).unwrap(), Vec::new());
    let landed = merged_in_train_commits(&db, KEY).unwrap();
    assert_eq!(
        landed.get(&format!(
            "https://github.com/{}/pull/10",
            REPO.to_lowercase()
        )),
        Some(&"c0ffee".to_owned())
    );
    assert_eq!(s.board(), Vec::<Value>::new());
}

#[test]
fn a_train_is_declared_only_by_its_driver_the_main_session_or_the_orchestrator_and_on_slots_it_can_carry()
 {
    let s = Suite::new();
    let first = s.order("fix-one", &[]).slot().to_string();
    let second = s.order("fix-one", &[]).slot().to_string();
    let declare = |who: &str, extra: &[&str]| {
        s.train(
            Some(who),
            "declare",
            &[&["--repo", REPO][..], extra].concat(),
        )
    };

    let unknown = declare(ANN, &["--slots", "9"]);
    assert_eq!(
        unknown.error(),
        "no slot #9 in this workspace: a train carries slots that were ordered"
    );
    let stranger = declare(REV, &["--driver", ANN, "--slots", &first]);
    assert_eq!(
        stranger.error(),
        "Rev declares a train for another session only as the main session or the orchestrator"
    );
    let dev = s.order("fix-one", &["--base", "dev"]).slot().to_string();
    let other_lane = declare(ANN, &["--slots", &dev]);
    assert!(
        other_lane.error().contains("targets dev, the train"),
        "{}",
        other_lane.out
    );
    assert_eq!(s.cancel(2).code, 0);
    let cancelled = declare(ANN, &["--slots", &second]);
    assert!(
        cancelled
            .error()
            .contains("slot #2 is cancelled: only an ordered or ready slot is carried"),
        "{}",
        cancelled.out
    );

    let declared = declare(ANN, &["--slots", &first]);
    assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
    let again = declare(ANN, &["--slots", &first]);
    assert!(
        again.error().contains("Ann already declares a train on"),
        "{}",
        again.out
    );
    // The main session declares for another driver; a slot rides one train at a time.
    let taken = declare(MAIN, &["--driver", REV, "--slots", &first]);
    assert!(
        taken.error().contains("slot #1 is already carried by"),
        "{}",
        taken.out
    );
}

#[test]
fn slots_are_put_on_and_taken_off_a_declared_train_by_its_id_and_an_ordered_one_stays_ordered() {
    let s = Suite::new();
    let first = s.order("fix-one", &[]).slot();
    let second = s.order("fix-one", &[]).slot();
    let declared = s.train(
        Some(ANN),
        "declare",
        &["--repo", REPO, "--slots", &first.to_string()],
    );
    assert_eq!(declared.code, 0, "{}{}", declared.out, declared.err);
    let id = declared.json()["id"].to_string();

    let added = s.train(
        Some(ANN),
        "add",
        &["--id", &id, "--carried", &second.to_string()],
    );
    assert_eq!(added.code, 0, "{}{}", added.out, added.err);
    assert_eq!(added.json()["carries"], json!([1, 2]));
    let dropped = s.train(
        Some(ORCH),
        "drop",
        &[
            "--id",
            &id,
            "--carried",
            &first.to_string(),
            "--note",
            "its work moved elsewhere",
        ],
    );
    assert_eq!(dropped.code, 0, "{}{}", dropped.out, dropped.err);
    assert_eq!(
        (
            &dropped.json()["slot"],
            &dropped.json()["state"],
            &dropped.json()["train"]
        ),
        (&json!(1), &json!("ordered"), &Value::Null)
    );
    let last = s.train(
        Some(ANN),
        "drop",
        &[
            "--id",
            &id,
            "--carried",
            &second.to_string(),
            "--note",
            "nothing left",
        ],
    );
    assert!(
        last.error().contains("is all") && last.error().contains("end the train instead"),
        "{}",
        last.out
    );
    let ended = s.train(
        Some(ANN),
        "end",
        &["--id", &id, "--note", "nothing to stack"],
    );
    assert_eq!(ended.code, 0, "{}{}", ended.out, ended.err);
    assert_eq!(
        s.states(),
        [(1, "ordered".to_owned()), (2, "ordered".to_owned())]
    );
}

#[test]
fn train_declaration_rolls_back_if_an_ordered_or_preparing_carriage_is_held() {
    for attached in [false, true] {
        let s = Suite::new();
        let first = s.order("fix-one", &[]).slot();
        let held = s.order("fix-one", &[]).slot();
        if attached {
            s.pr(REPO, 11, "OPEN", "main", HEAD2);
            assert_eq!(s.attach(held, 11).code, 0);
        }
        assert_eq!(
            s.update(held, &["--hold=true", "--reason", "wait for approval"])
                .code,
            0
        );
        let db = s.db();
        let new = crate::merge::train::NewTrain {
            repo: REPO,
            repo_id: s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap(),
            base: "main",
            driver: ANN,
            branch: None,
            slots: &[first, held],
            note: None,
        };
        let refused = crate::merge::train::declare_train(&db, KEY, &new, T0).unwrap_err();
        assert!(refused.message().contains("wait for approval"));
        assert_eq!(crate::merge::train::open_trains_of(&db, KEY).unwrap(), []);
        assert_eq!(active_members(&db, KEY).unwrap(), []);
        assert_eq!(count_events(&db, KEY, first, "carried").unwrap(), 0);

        assert_eq!(s.update(held, &["--hold=false"]).code, 0);
        let (_, taken) = crate::merge::train::declare_train(&db, KEY, &new, T0).unwrap();
        assert_eq!(
            taken.iter().map(|slot| slot.slot_no).collect::<Vec<_>>(),
            [first, held]
        );
    }
}

#[test]
fn a_member_hold_blocks_train_readiness_and_call_until_released() {
    let s = Suite::new();
    s.declared_from_ordered_slots();
    let train = s.train_slot_adopting_the_declaration();
    let hold = ["--hold=true", "--reason", "wait for approval"];

    assert_eq!(s.update(1, &hold).code, 0);
    assert!(
        s.update(train, &["--ready"])
            .error()
            .contains("wait for approval")
    );
    assert_eq!(s.slot(train).state.as_str(), "preparing");

    assert_eq!(s.update(1, &["--hold=false"]).code, 0);
    assert_eq!(s.update(train, &["--ready"]).code, 0);
    assert_eq!(s.update(1, &hold).code, 0);
    assert!(s.call(train).error().contains("wait for approval"));
    assert_eq!(s.slot(train).state.as_str(), "preparing");

    assert_eq!(s.update(1, &["--hold=false"]).code, 0);
    assert_eq!(s.update(train, &["--ready"]).code, 0);
    assert_eq!(s.call(train).code, 0);
    assert_eq!(s.update(1, &hold).code, 0);
    let stopped = s.slot(train);
    assert_eq!(stopped.state.as_str(), "preparing");
    assert_eq!(stopped.called_ts, None);
    assert!(stopped.note.unwrap().contains("wait for approval"));
}

#[test]
fn dropping_a_held_carriage_ends_only_its_train_and_blocks_every_head_of_its_pr() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let train = s.train_slot_adopting_the_declaration();
    assert_eq!(s.update(train, &["--ready"]).code, 0);
    assert_eq!(s.call(train).code, 0);
    assert_eq!(
        s.update(1, &["--hold=true", "--reason", "wait for approval"])
            .code,
        0
    );
    s.pr_body(REPO, 20, "OPEN", "main", HEAD3, "Carries #10, #11\n");
    let dropped = s.train(
        Some(ANN),
        "drop",
        &[
            "--slot",
            &train.to_string(),
            "--carried",
            "1",
            "--note",
            "ship the other patch",
        ],
    );
    assert_eq!(dropped.code, 0, "{}", dropped.out);
    assert_eq!(s.slot(1).hold.as_deref(), Some("wait for approval"));
    assert_eq!(
        train_of_id(&s.db(), KEY, id).unwrap().unwrap().state,
        TrainState::Ended
    );
    assert_eq!(s.slot(1).state.as_str(), "preparing");
    s.pr_body(REPO, 20, "OPEN", "main", HEAD3, "Ticket: fix-two\n");
    let refused = s.update(train, &["--head", HEAD3, "--ready"]);
    assert!(
        refused
            .error()
            .contains("train ended after a held carriage left"),
        "{}",
        refused.out
    );
    assert_eq!(
        s.call(2).code,
        0,
        "the unheld member can still land on its own"
    );
    let other = s.ready("fix-two", 30, HEAD2, &[]);
    let refused = s.train(
        Some(ANN),
        "add",
        &[
            "--slot",
            &other.to_string(),
            "--carried",
            &train.to_string(),
        ],
    );
    assert!(
        refused
            .error()
            .contains("train ended after a held carriage left"),
        "{}",
        refused.out
    );
}

#[test]
fn a_held_drop_during_assembly_retires_its_output_even_without_carries_prose() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots().to_string();
    assert_eq!(
        s.update(1, &["--hold=true", "--reason", "wait for approval"])
            .code,
        0
    );
    let dropped = s.train(
        Some(ANN),
        "drop",
        &[
            "--id",
            &id,
            "--carried",
            "1",
            "--note",
            "ship the other patch",
        ],
    );
    assert_eq!(dropped.code, 0, "{}", dropped.out);
    s.pr_body(REPO, 11, "OPEN", "main", HEAD2, "Ticket: fix-one\n");
    assert_eq!(s.attach(2, 11).code, 0);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let train = s.order("fix-two", &["--branch", "train/fix-two"]).slot();
    let refused = s.attach(train, 20);
    assert!(
        refused
            .error()
            .contains("train ended after a held carriage left"),
        "{}",
        refused.out
    );
    s.pr_body(REPO, 22, "OPEN", "main", HEAD3, "Ticket: fix-one\n");
    let base_id = s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap();
    let fork = s.order("fix-one", &["--branch", "feat/fork"]).slot();
    {
        let mut views = lock(&s.gh.views);
        let view = views.get_mut(&format!("{STORED}#22")).unwrap();
        view["headRefName"] = json!("train/fix-two");
        view["headRepositoryId"] = json!(null);
    }
    assert!(
        s.attach(fork, 22)
            .error()
            .contains("did not prove the source")
    );
    lock(&s.gh.views).get_mut(&format!("{STORED}#22")).unwrap()["headRepositoryId"] =
        json!(base_id + 1);
    assert_eq!(
        s.attach(fork, 22).code,
        0,
        "a fork's distinct branch is not retired"
    );
    assert_eq!(s.update(fork, &["--ready"]).code, 0);
    assert_eq!(s.slot(1).hold.as_deref(), Some("wait for approval"));
    assert_eq!(s.update(2, &["--ready"]).code, 0);
    assert_eq!(s.call(2).code, 0);
    s.pr_body(REPO, 21, "OPEN", "main", HEAD3, "Ticket: fix-one\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#21")).unwrap()["headRefName"] =
        json!("train/fix-one");
    let other = s.order("fix-one", &["--branch", "train/fix-one"]).slot();
    assert_eq!(
        s.attach(other, 21).code,
        0,
        "another ticket's branch was not retired"
    );
}

#[test]
fn a_legacy_declaration_retires_its_unique_proven_pending_output_before_reattach() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let output = s.order("fix-two", &["--branch", "train/fix-two"]).slot();
    let repo_id = s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap();
    let db = s.db();
    db.conn()
        .execute(
            "DELETE FROM merge_event WHERE workspace=?1 AND slot_no=-?2",
            rusqlite::params![KEY, id],
        )
        .unwrap();
    db.conn()
        .execute(
            "UPDATE task_links SET repo_id=?1 WHERE workspace=?2 AND slot_no=?3",
            rusqlite::params![repo_id, KEY, output],
        )
        .unwrap();
    let observed = Slot {
        pr: Some(20),
        ..s.slot(output)
    };
    crate::merge::train::record_source_in(&db, &observed, Some(repo_id), "train/fix-two", T0)
        .unwrap();
    assert_eq!(s.update(1, &["--hold=true", "--reason", "wait"]).code, 0);
    let response = s.train(
        Some(ANN),
        "drop",
        &[
            "--id",
            &id.to_string(),
            "--carried",
            "1",
            "--note",
            "keep it out",
        ],
    );
    assert_eq!(response.code, 0, "{}", response.out);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    assert!(
        s.attach(output, 20)
            .error()
            .contains("train ended after a held carriage left")
    );
}

#[test]
fn a_held_departure_can_end_an_old_declaration_without_an_output() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let db = s.db();
    db.conn()
        .execute(
            "DELETE FROM merge_event WHERE workspace=?1 AND slot_no=-?2",
            rusqlite::params![KEY, id],
        )
        .unwrap();
    assert_eq!(s.update(1, &["--hold=true", "--reason", "wait"]).code, 0);
    let response = s.train(
        Some(ANN),
        "drop",
        &[
            "--id",
            &id.to_string(),
            "--carried",
            "1",
            "--note",
            "keep it out",
        ],
    );
    assert_eq!(response.code, 0, "{}", response.out);
    assert_eq!(
        train_of_id(&db, KEY, id).unwrap().unwrap().state,
        TrainState::Ended
    );
    assert!(s.slot(1).hold.is_some());
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let ordinary = s.order("fix-two", &[]).slot();
    assert_eq!(
        s.attach(ordinary, 20).code,
        0,
        "there was no proven output to retire"
    );
}

#[test]
fn ambiguous_old_candidates_cannot_consume_a_pending_output() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let output = s.order("fix-two", &["--branch", "train/fix-two"]).slot();
    let other = s.order("fix-one", &["--branch", "train/fix-one"]).slot();
    let repo_id = s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap();
    let db = s.db();
    db.conn()
        .execute(
            "DELETE FROM merge_event WHERE workspace=?1 AND slot_no=-?2",
            rusqlite::params![KEY, id],
        )
        .unwrap();
    db.conn()
        .execute(
            "UPDATE task_links SET repo_id=?1 WHERE workspace=?2 AND slot_no IN (?3,?4)",
            rusqlite::params![repo_id, KEY, output, other],
        )
        .unwrap();
    assert_eq!(
        s.update(1, &["--hold=true", "--reason", "keep it out"])
            .code,
        0
    );
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    assert!(
        s.attach(output, 20)
            .error()
            .contains("ambiguous old train declaration")
    );
    assert!(
        crate::store::task_links::pending_of_slot(&db, KEY, output)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        train_of_id(&db, KEY, id).unwrap().unwrap().state,
        TrainState::Assembling
    );
}

#[test]
fn pending_train_outputs_and_carriage_memberships_cannot_claim_each_other() {
    let s = Suite::new();
    let slot = s
        .order("fix-one", &["--branch", "train/prospective"])
        .slot();
    let id = s.declared_from_ordered_slots();
    let declared = id.to_string();
    let add = ["--id", &declared, "--carried", &slot.to_string()];
    assert_eq!(s.train(Some(ANN), "add", &add).code, 0);
    let response = s.train(
        Some(ANN),
        "declare",
        &[
            "--repo",
            REPO,
            "--base",
            "release",
            "--branch",
            "train/prospective",
        ],
    );
    assert!(response.error().contains("rides another train"));

    let reserved = s.order("fix-one", &["--branch", "train/fix-two"]).slot();
    let response = s.train(
        Some(ANN),
        "add",
        &["--id", &declared, "--carried", &reserved.to_string()],
    );
    assert!(response.error().contains("a train never carries a train"));
    assert!(
        crate::merge::train::carrying_slot(&s.db(), KEY, reserved)
            .unwrap()
            .is_none()
    );
}

#[test]
fn an_attach_cannot_claim_a_reserved_output_on_a_stale_holder_read() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let output = s.order("fix-two", &["--branch", "train/fix-two"]).slot();
    let db = s.db();
    s.gh.after_pr_read(REPO, 20, move || {
        db.conn()
            .execute(
                "UPDATE merge_slot SET session='Bob' WHERE workspace=?1 AND slot_no=?2",
                rusqlite::params![KEY, output],
            )
            .unwrap();
    });
    let refused = s.attach(output, 20);
    assert!(refused.error().contains("changed while attaching"));
    assert!(s.slot(output).pr.is_none());
    assert_eq!(
        train_of_id(&s.db(), KEY, id).unwrap().unwrap().state,
        TrainState::Assembling
    );
}

#[test]
fn carries_cannot_transfer_another_lanes_reserved_output() {
    let s = Suite::new();
    let first = s.declared_from_ordered_slots();
    let carried = s.order("fix-one", &["--base", "release"]).slot();
    let carriers = carried.to_string();
    let declare = |branch| {
        s.train(
            Some(ANN),
            "declare",
            &[
                "--repo", REPO, "--base", "release", "--branch", branch, "--slots", &carriers,
            ],
        )
    };
    assert!(
        declare("train/fix-two")
            .error()
            .contains("already belongs to an open train")
    );
    assert!(
        crate::merge::train::carrying_slot(&s.db(), KEY, carried)
            .unwrap()
            .is_none()
    );
    let second = declare("train/release");
    assert_eq!(second.code, 0, "{}", second.out);
    let second = second.json()["id"].as_i64().unwrap();
    let candidate = s
        .order(
            "fix-two",
            &["--base", "release", "--branch", "feat/release"],
        )
        .slot();
    s.pr_body(REPO, 20, "OPEN", "release", HEAD20, "Carries #10\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    assert!(
        s.attach(candidate, 20)
            .error()
            .contains("reserved by another train")
    );
    assert!(s.slot(candidate).pr.is_none());
    s.pr_body(REPO, 20, "OPEN", "release", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/release");
    let attached = s.attach(candidate, 20);
    assert_eq!(attached.code, 0, "{}", attached.out);
    assert_eq!(
        train_of_id(&s.db(), KEY, first).unwrap().unwrap().state,
        TrainState::Assembling
    );
    assert_eq!(
        train_of_id(&s.db(), KEY, second).unwrap().unwrap().state,
        TrainState::Live
    );
}

#[test]
fn an_active_carriage_cannot_acknowledge_a_hold_after_the_train_merges() {
    let s = Suite::new();
    s.declared_from_ordered_slots();
    let no = s.train_slot_adopting_the_declaration();
    let train_slot = s.slot(no);
    let db = s.db();
    merged_in(&db, KEY, &train_slot, T0).unwrap();
    let refused = crate::merge::slots::refresh(
        &db,
        KEY,
        1,
        &crate::merge::slots::Update {
            hold: Some(crate::merge::slots::HoldEdit::Hold("wait".to_owned())),
            ..Default::default()
        },
        T0 + 1.0,
    )
    .unwrap_err();
    assert!(refused.message().contains("train already merged"));
    assert!(
        crate::merge::slots::slot_of_no(&db, KEY, 1)
            .unwrap()
            .unwrap()
            .hold
            .is_none()
    );
}

#[test]
fn a_learned_destination_id_fences_a_legacy_pr_alias_without_link_ids() {
    let s = Suite::new();
    let original = s.ready("fix-two", 20, HEAD20, &[]);
    let db = s.db();
    let alias = "/other";
    init_workspace(&db, alias, "Al", T0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute(
            "DELETE FROM task_links WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, original],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace,slug,title,session,created_ts)
        VALUES (?1,'alias','','Al',?2)",
            rusqlite::params![alias, T0],
        )
        .unwrap();
    db.conn().execute(
        "INSERT INTO merge_slot (workspace,slot_no,repo,pr,base,slug,session,state,head_sha,ordered_ts,phase_ts,updated_ts)
         VALUES (?1,1,?2,20,'main','alias','Al','preparing',?3,?4,?4,?4)",
        rusqlite::params![alias, STORED, HEAD20, T0],
    ).unwrap();
    let slot = s.slot(original);
    db.tx(|_| {
        assert!(
            crate::merge::train::dispatch_blocker(
                &db,
                &slot,
                Some(20),
                Some(42),
                Some(42),
                "feat/resolved",
                T0
            )?
            .is_none()
        );
        crate::merge::train::record_land_dispatch_in(&db, &slot, T0)?;
        Ok::<_, overlord_core::Error>(())
    })
    .unwrap();
    let refused = crate::merge::slots::refresh(
        &db,
        alias,
        1,
        &crate::merge::slots::Update {
            hold: Some(crate::merge::slots::HoldEdit::Hold("wait".to_owned())),
            ..Default::default()
        },
        T0 + 1.0,
    )
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("already handed this pull request off")
    );
}

#[test]
fn an_ordinary_native_dispatch_fences_late_holds_on_its_pr_alias() {
    let s = Suite::new();
    let original = s.ready("fix-two", 20, HEAD20, &[]);
    let db = s.db();
    let alias = "/other";
    init_workspace(&db, alias, "Al", T0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace,slug,title,session,created_ts)
        VALUES (?1,'alias','','Al',?2)",
            rusqlite::params![alias, T0],
        )
        .unwrap();
    db.conn().execute(
        "INSERT INTO merge_slot (workspace,slot_no,repo,pr,base,slug,session,state,head_sha,ordered_ts,phase_ts,updated_ts)
         VALUES (?1,1,?2,20,'main','alias','Al','preparing',?3,?4,?4,?4)",
        rusqlite::params![alias, STORED, HEAD20, T0],
    ).unwrap();
    crate::merge::train::record_land_dispatch_in(&db, &s.slot(original), T0).unwrap();
    let refused = crate::merge::slots::refresh(
        &db,
        alias,
        1,
        &crate::merge::slots::Update {
            hold: Some(crate::merge::slots::HoldEdit::Hold("wait".to_owned())),
            ..Default::default()
        },
        T0 + 1.0,
    )
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("already handed this pull request off")
    );
}

#[test]
fn an_assembling_output_cannot_acknowledge_a_hold_after_handoff() {
    let s = Suite::new();
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Ticket: fix-two\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let own = s.order("fix-two", &["--branch", "train/fix-two"]).slot();
    assert_eq!(s.attach(own, 20).code, 0);
    crate::merge::slots::event(
        &s.db(),
        KEY,
        own,
        T0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD20} queue"),
    )
    .unwrap();
    let _ = s.declared_from_ordered_slots();
    for no in [own, own + 1] {
        let refused = s.update(no, &["--hold=true", "--reason", "wait for approval"]);
        assert!(
            refused
                .error()
                .contains("already handed this pull request off"),
            "{}",
            refused.out
        );
        assert!(s.slot(no).hold.is_none());
    }
}

#[test]
fn a_live_train_matches_renamed_repo_and_branch_aliases_even_with_no_local_slot() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let own = s.train_slot_adopting_the_declaration();
    let db = s.db();
    let repo_id = db
        .conn()
        .query_row(
            "SELECT repo_id FROM task_links WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, own],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();
    let renamed = "renamed/repo";
    let key = "/other";
    init_workspace(&db, key, "Al", T0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace,slug,title,session,created_ts)
        VALUES (?1,'alias','','Al',?2)",
            rusqlite::params![key, T0],
        )
        .unwrap();
    for (pr, branch) in [(20, "another-head"), (21, "train/fix-two")] {
        db.conn().execute(
            "INSERT INTO merge_slot (workspace,slot_no,repo,pr,base,slug,session,state,head_sha,ordered_ts,phase_ts,updated_ts)
             VALUES (?1,?2,?3,?2,'release','alias','Al','called',?4,?5,?5,?5)",
            rusqlite::params![key, pr, renamed, HEAD20, T0],
        ).unwrap();
        db.conn().execute(
            "INSERT INTO task_links (workspace,slug,repo,pr,state,branch,how,slot_no,seen_ts,repo_id)
             VALUES (?1,'alias',?2,?3,'open',?4,'merge-slot',?3,?5,?6)",
            rusqlite::params![key, renamed, pr, branch, T0, repo_id],
        ).unwrap();
        let alias = crate::merge::slots::slot_of_no(&db, key, pr)
            .unwrap()
            .unwrap();
        crate::merge::train::record_source_in(&db, &alias, Some(repo_id), branch, T0).unwrap();
    }
    db.conn()
        .execute("UPDATE merge_train SET slot_no=NULL WHERE id=?1", [id])
        .unwrap();
    let hold = crate::merge::slots::Update {
        hold: Some(crate::merge::slots::HoldEdit::Hold("wait".to_owned())),
        ..Default::default()
    };
    crate::merge::slots::refresh(&db, KEY, 1, &hold, T0 + 1.0).unwrap();
    for pr in [20, 21] {
        let slot = crate::merge::slots::slot_of_no(&db, key, pr)
            .unwrap()
            .unwrap();
        assert_eq!(slot.state.as_str(), "preparing");
        assert!(
            crate::merge::train::hold_blocker(&db, &slot)
                .unwrap()
                .unwrap()
                .contains("held in another workspace")
        );
    }
    crate::merge::slots::refresh(
        &db,
        KEY,
        1,
        &crate::merge::slots::Update {
            hold: Some(crate::merge::slots::HoldEdit::Release),
            ..Default::default()
        },
        T0 + 2.0,
    )
    .unwrap();
    crate::merge::slots::event(
        &db,
        key,
        20,
        T0 + 3.0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD20} queue"),
    )
    .unwrap();
    let refused = crate::merge::slots::refresh(&db, KEY, 1, &hold, T0 + 4.0).unwrap_err();
    assert!(
        refused
            .message()
            .contains("already handed this pull request off")
    );
}

#[test]
fn merging_a_held_carriage_outside_ends_its_train_and_keeps_the_output_fenced_after_repo_rename() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    let no = s.train_slot_adopting_the_declaration();
    assert_eq!(
        s.update(1, &["--hold=true", "--reason", "keep this out"])
            .code,
        0
    );
    let db = s.db();
    let carriage = active_members(&db, KEY)
        .unwrap()
        .into_iter()
        .find(|m| m.slot_no == 1)
        .unwrap();
    assert!(crate::merge::train::carried_settled_outside(&db, KEY, &carriage, true, T0).unwrap());
    assert_eq!(
        train_of_id(&db, KEY, id).unwrap().unwrap().state,
        TrainState::Ended
    );
    let repo_id = db
        .conn()
        .query_row(
            "SELECT repo_id FROM task_links WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, no],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();
    let moved = crate::store::task_links::Moved {
        repo_id,
        to: "other/renamed".to_owned(),
        deleted: false,
    };
    crate::merge::repo_moves::adopt_repo(&db, KEY, REPO, repo_id + 1, &[moved]).unwrap();
    let slot = crate::merge::slots::slot_of_no(&db, KEY, no)
        .unwrap()
        .unwrap();
    assert_eq!(slot.repo, "other/renamed");
    assert!(
        crate::merge::train::hold_blocker(&db, &slot)
            .unwrap()
            .unwrap()
            .contains("train ended")
    );
}

#[test]
fn a_held_declaration_cannot_adopt_an_already_dispatched_pr() {
    let s = Suite::new();
    let own = s.ready("fix-two", 20, HEAD20, &[]);
    let id = s.declared_from_ordered_slots();
    for (slot, pr, head) in [(2, 10, SHA), (3, 11, HEAD2)] {
        s.pr_body(REPO, pr, "OPEN", "main", head, "Ticket: fix-one\n");
        assert_eq!(s.attach(slot, pr).code, 0);
    }
    assert_eq!(
        s.update(2, &["--hold=true", "--reason", "wait for approval"])
            .code,
        0
    );
    crate::merge::slots::event(
        &s.db(),
        KEY,
        own,
        T0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD20} queue"),
    )
    .unwrap();
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let refused = s.attach(own, 20);
    assert!(
        refused
            .error()
            .contains("held declaration needs a new pull request")
    );
    assert_eq!(
        train_of_id(&s.db(), KEY, id).unwrap().unwrap().state,
        TrainState::Assembling
    );
}

#[test]
fn a_member_hold_cannot_be_acknowledged_if_its_own_pr_was_handed_off() {
    let s = Suite::new();
    let member = s.ready("fix-one", 10, SHA, &[]);
    crate::merge::slots::event(&s.db(), KEY, member, T0, crate::merge::land::MERGED, HEAD3)
        .unwrap();
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10\n");
    let train = s.order("fix-two", &[]).slot();
    assert_eq!(s.attach(train, 20).code, 0);
    let refused = s.update(member, &["--hold=true", "--reason", "wait for approval"]);
    assert!(
        refused
            .error()
            .contains("already handed this pull request off")
    );
    assert_eq!(s.slot(member).hold, None);
}

#[test]
fn a_train_never_carries_a_slot_of_another_repository() {
    let s = Suite::new();
    let db = s.db();
    let foreign = crate::merge::slots::order(
        &db,
        KEY,
        &crate::merge::slots::NewOrder {
            repo: "Other/repo",
            repo_id: None,
            base: "main",
            default_base: "main",
            slug: "fix-one",
            session: ANN,
            branch: "feat/x",
            areas: &[],
            size: crate::merge::slots::Size::Small,
            eta_minutes: None,
            depends: &[],
            note: None,
        },
        T0,
    )
    .unwrap();
    let refused = crate::merge::train::declare_train(
        &db,
        KEY,
        &crate::merge::train::NewTrain {
            repo: REPO,
            repo_id: s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap(),
            base: "main",
            driver: ANN,
            branch: None,
            slots: &[foreign.slot_no],
            note: None,
        },
        T0,
    )
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("a train carries slots of its own repository"),
        "{}",
        refused.message()
    );
    assert_eq!(
        crate::merge::train::open_trains_of(&db, KEY).unwrap().len(),
        0,
        "the refused declaration leaves no train behind"
    );
}

#[test]
fn train_first_and_repeated_adds_record_current_heads_without_duplicate_carriages() {
    let s = Suite::new();
    s.ready("fix-one", 10, SHA, &[]);
    s.pr(REPO, 20, "OPEN", "main", HEAD20);
    let train_slot = s.order("fix-two", &["--depends", "1"]).slot();
    assert_eq!(s.attach(train_slot, 20).code, 0);
    let args = ["--slot", "2", "--carried", "1"];
    let mut train_id = None;

    for head in [HEAD2, HEAD3] {
        s.pr(REPO, 10, "OPEN", "main", head);
        let added = s.train(Some(ORCH), "add", &args);
        assert_eq!(added.code, 0, "{} {}", added.out, added.err);
        assert_eq!(added.json()["carries"], json!([1]));
        let id = added.json()["id"].as_i64().unwrap();
        assert_eq!(*train_id.get_or_insert(id), id);

        let members = active_members(&s.db(), KEY).unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].head_sha, head);
        assert_eq!(s.slot(1).head_sha, head);
        assert_eq!(s.slot(1).state.as_str(), "preparing");
        assert_eq!(s.slot(2).depends, Vec::<i64>::new());
    }

    let db = s.db();
    assert_eq!(count_events(&db, KEY, 1, "carried").unwrap(), 1);
    assert_eq!(count_events(&db, KEY, 2, "dependency-waived").unwrap(), 1);
}

#[test]
fn train_add_to_the_same_pr_keeps_the_existing_driver_before_repointing() {
    let s = Suite::new();
    s.ready("fix-one", 10, SHA, &[]);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10\n");
    assert_eq!(s.attach(s.order("fix-two", &[]).slot(), 20).code, 0);
    assert_eq!(s.cancel(2).code, 0);
    let db = s.db();
    let read = || {
        crate::merge::train::train_of_pr(&db, KEY, REPO, 20)
            .unwrap()
            .unwrap()
    };
    let ended = read();

    // Model an attached slot not yet adopted by the earlier train's row.
    ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: REPO,
            base: "main",
            pr: 20,
            slug: "fix-two",
            session: REV,
            head: HEAD20,
        },
        T0 + 1.0,
    );
    let args = ["--slot", "3", "--carried", "1"];
    let refused = s.train(Some(REV), "add", &args);
    assert!(
        refused
            .error()
            .contains("is changed by its own session (Ann)"),
        "{}",
        refused.out
    );
    assert_eq!(read(), ended);

    let added = s.train(Some(ANN), "add", &args);
    assert_eq!(added.code, 0, "{} {}", added.out, added.err);
    let current = read();
    assert_eq!(
        (current.id, current.slot_no, current.state),
        (ended.id, Some(3), TrainState::Live)
    );
    assert_eq!(current.driver, ANN);
    assert_eq!(added.json()["carries"], json!([1]));
}

#[test]
fn a_train_pull_request_that_returns_on_a_new_slot_is_the_same_train_again() {
    let s = Suite::new();
    s.declared_from_ordered_slots();
    let first_slot = s.train_slot_adopting_the_declaration();
    let cancelled = s.cancel(first_slot);
    assert_eq!(cancelled.code, 0, "{}{}", cancelled.out, cancelled.err);
    let ended = crate::merge::train::train_of_pr(&s.db(), KEY, REPO, 20)
        .unwrap()
        .unwrap();
    assert_eq!(ended.state, TrainState::Ended);

    // The same pull request, ordered again on a new slot: the train row follows it instead of a second one being made.
    let second_slot = s.order("fix-two", &[]).slot();
    let again = s.attach(second_slot, 20);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    let train = crate::merge::train::train_of_pr(&s.db(), KEY, REPO, 20)
        .unwrap()
        .unwrap();
    assert_eq!(
        (train.id, train.state, train.slot_no),
        (ended.id, TrainState::Live, Some(second_slot))
    );
}

#[test]
fn a_cancelled_slot_leaves_its_open_pull_request_holding_the_ticket_until_github_closes_it() {
    let s = Suite::new();
    let db = s.db();
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
             VALUES (?1, 'fix-one', 'alice-dev/minutier', 10, 'open', 'feat/x', 'branch', 1)",
            [KEY],
        )
        .unwrap();
    let holds = || -> bool {
        db.conn()
            .query_row(
                &format!(
                    "SELECT {} FROM subjects s WHERE s.workspace=?1 AND s.slug='fix-one'",
                    crate::store::task_links::HAS_OPEN_PR_SQL
                ),
                [KEY],
                |r| r.get(0),
            )
            .unwrap()
    };
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert!(holds());
    assert_eq!(s.cancel(slot).code, 0);
    assert!(
        holds(),
        "a session cancelling its slot says nothing of the pull request"
    );
    crate::merge::slots::event(&db, KEY, slot, T0, "closed-outside", SHA).unwrap();
    assert!(
        !holds(),
        "a pull request closed on GitHub releases the ticket"
    );
}

#[test]
fn a_slot_takes_only_a_pull_request_of_its_own_repository() {
    let s = Suite::new();
    let slot = s.order("fix-one", &[]).slot();
    let db = s.db();
    let other = crate::merge::facts::HeadOf {
        repo: "Other/repo",
        pr: 10,
        base: "main",
        sha: SHA,
    };
    let wrong_repo = crate::merge::slots::attach(&db, KEY, slot, &other, T0).unwrap_err();
    assert!(
        wrong_repo.message().contains("is for"),
        "{}",
        wrong_repo.message()
    );
    assert_eq!(
        crate::merge::slots::slot_of_no(&db, KEY, slot)
            .unwrap()
            .unwrap()
            .state,
        crate::merge::slots::SlotState::Ordered
    );
}

#[test]
fn a_train_s_own_slot_never_waits_on_the_slots_it_carries_and_is_called_once_ready() {
    let s = Suite::new();
    let id = s.declared_from_ordered_slots();
    for (slot, pr, head) in [(1, 10, SHA), (2, 11, HEAD2)] {
        s.pr_body(REPO, pr, "OPEN", "main", head, "Ticket: fix-one\n");
        assert_eq!(s.attach(slot, pr).code, 0);
        assert_eq!(s.update(slot, &["--ready"]).code, 0);
    }

    // Its driver cannot name the carried slots as dependencies: they land with the train.
    let refused = s.order("fix-two", &["--depends", "1", "--depends", "2"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().starts_with(&format!(
            "--depends names slot #1, which rides the merge train `{STORED} (assembling)`"
        )),
        "{}",
        refused.error()
    );

    // A slot that already holds such a dependency (written before this rule) loses it when it adopts the train.
    let train_slot = s.order("fix-two", &[]).slot();
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET depends='[1,2]' WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, train_slot],
        )
        .unwrap();
    let db = s.db();
    let before = s.slot(train_slot);
    let declared = train_of_id(&db, KEY, id).unwrap().unwrap();
    let members = active_members(&db, KEY).unwrap();
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11, #999\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    let refused = s.attach(train_slot, 20);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("#999 has no slot"),
        "{}",
        refused.out
    );
    assert_eq!(s.slot(train_slot), before);
    assert_eq!(train_of_id(&db, KEY, id).unwrap(), Some(declared));
    assert_eq!(active_members(&db, KEY).unwrap(), members);
    assert_eq!(
        count_events(&db, KEY, train_slot, "dependency-waived").unwrap(),
        0
    );

    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11\n");
    lock(&s.gh.views).get_mut(&format!("{STORED}#20")).unwrap()["headRefName"] =
        json!("train/fix-two");
    assert_eq!(s.attach(train_slot, 20).code, 0);
    assert_eq!(s.slot(train_slot).depends, Vec::<i64>::new());
    assert_eq!(
        count_events(&s.db(), KEY, train_slot, "dependency-waived").unwrap(),
        1
    );

    assert_eq!(s.update(train_slot, &["--ready"]).code, 0);
    let plan = s
        .run_as(None, &["merge", "plan", "--project", KEY, "--json"])
        .json();
    assert_eq!(plan["callable"], json!([train_slot]));
    let called = s.call(train_slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}

#[test]
fn a_dependency_on_a_slot_its_own_train_carries_never_holds_the_train_back() {
    let s = Suite::new();
    let _id = s.declared_from_ordered_slots();
    let train_slot = s.train_slot_adopting_the_declaration();
    // Written straight to the row, as an older overlord did: the plan and the call see through it.
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET depends='[1,2]' WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, train_slot],
        )
        .unwrap();
    assert_eq!(s.update(train_slot, &["--ready"]).code, 0);
    let plan = s
        .run_as(None, &["merge", "plan", "--project", KEY, "--json"])
        .json();
    assert_eq!(plan["callable"], json!([train_slot]));
    let called = s.call(train_slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}

#[test]
fn a_slot_cannot_depend_on_a_carried_slot_and_may_once_the_train_merged() {
    let s = Suite::new();
    let _id = s.declared_from_ordered_slots();
    let train_slot = s.train_slot_adopting_the_declaration();

    let refused = s.order("fix-two", &["--depends", "1"]);
    assert!(
        refused.error().contains("which rides the merge train")
            && refused.error().contains("lands when the train merges"),
        "{}",
        refused.error()
    );
    let later = s.order("fix-two", &[]).slot();
    let update = s.update(later, &["--depends", "2"]);
    assert!(
        update.error().starts_with(&format!(
            "slot #{later} depends on slot #2, which rides the merge train"
        )),
        "{}",
        update.error()
    );

    // The train merges, and what it carried with it.
    let db = s.db();
    let live = slot_of_no(&db, KEY, train_slot).unwrap().unwrap();
    let now = T0 + 900.0;
    assert!(settle(&db, KEY, &live, &Settled::Merged { called: false }, now).unwrap());
    merged_in(&db, KEY, &live, now).unwrap();
    for member in active_members(&db, KEY).unwrap() {
        carried_merged(&db, KEY, &member, "c0ffee", now).unwrap();
        end_member(&db, KEY, &member, "merged", now).unwrap();
    }

    // Now the dependency is a merged slot: accepted, and met.
    assert_eq!(
        s.update(later, &["--depends", "1"]).json()["depends"],
        json!([1])
    );
    s.pr_body(REPO, 30, "OPEN", "main", HEAD3, "Ticket: fix-two\n");
    assert_eq!(s.attach(later, 30).code, 0);
    assert_eq!(s.update(later, &["--ready"]).code, 0);
    let called = s.call(later);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}
