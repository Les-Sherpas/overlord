//! What a merge train and a carried slot refuse, each with the reason the caller is told.

use super::*;

use crate::merge::slots::{Update, count_events, refresh};
use crate::merge::train::{active_members, end_train, train_of_pr};

impl Suite {
    /// Ann's slot #1 (`fix-one` #10) ready, then slot #2 (`fix-two`) attached to train #20 whose body says `carries`.
    fn attach_train_carrying(&self, carries: &str) -> Ran {
        self.ready("fix-one", 10, SHA, &[]);
        self.pr_body(
            REPO,
            20,
            "OPEN",
            "main",
            HEAD20,
            &format!("Carries {carries}\n"),
        );
        let slot = self.order("fix-two", &[]).slot();
        self.attach(slot, 20)
    }
}

#[test]
fn train_first_add_refusal_creates_no_train() {
    let s = Suite::new();
    s.ready("fix-one", 10, SHA, &[]);
    s.pr(REPO, 20, "OPEN", "main", HEAD20);
    let train_slot = s.order("fix-two", &["--depends", "1"]).slot();
    assert_eq!(s.attach(train_slot, 20).code, 0);
    let initial_slot = s.slot(2);
    let initial_carriage = s.slot(1);

    let unauthorized = s.train(Some(REV), "add", &["--slot", "2", "--carried", "1"]);
    assert!(
        unauthorized
            .error()
            .contains("is changed by its own session"),
        "{}",
        unauthorized.out
    );
    let missing = s.train(Some(ANN), "add", &["--slot", "2", "--carried", "99"]);
    assert!(missing.error().contains("no slot #99"));
    s.pr(REPO, 10, "CLOSED", "main", HEAD2);
    let closed = s.train(Some(ANN), "add", &["--slot", "2", "--carried", "1"]);
    assert!(
        closed
            .error()
            .contains("only an open pull request is carried"),
        "{}",
        closed.out
    );

    let db = s.db();
    assert!(train_of_pr(&db, KEY, REPO, 20).unwrap().is_none());
    assert_eq!(active_members(&db, KEY).unwrap(), []);
    assert_eq!(s.slot(2), initial_slot);
    assert_eq!(s.slot(1), initial_carriage);
    assert_eq!(count_events(&db, KEY, 2, "carries").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 1, "carried").unwrap(), 0);
}

#[test]
fn a_held_carriage_cannot_be_added_to_a_prospective_or_declared_train() {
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
        let own = s.order("fix-two", &[]).slot();
        s.pr(REPO, 20, "OPEN", "main", HEAD20);
        assert_eq!(s.attach(own, 20).code, 0);

        let refused = s.train(
            Some(ANN),
            "add",
            &["--slot", &own.to_string(), "--carried", &held.to_string()],
        );
        assert!(refused.error().contains("wait for approval"));
        assert!(train_of_pr(&s.db(), KEY, REPO, 20).unwrap().is_none());

        let declared = s.train(
            Some(ANN),
            "declare",
            &["--repo", REPO, "--slots", &first.to_string()],
        );
        let id = declared.json()["id"].to_string();
        let add = ["--id", &id, "--carried", &held.to_string()];
        let refused = s.train(Some(ANN), "add", &add);
        assert!(refused.error().contains("wait for approval"));
        assert_eq!(active_members(&s.db(), KEY).unwrap()[0].slot_no, first);
        assert_eq!(count_events(&s.db(), KEY, held, "carried").unwrap(), 0);

        assert_eq!(s.update(held, &["--hold=false"]).code, 0);
        assert_eq!(s.train(Some(ANN), "add", &add).code, 0);
    }
}

#[test]
fn a_carriage_cannot_become_a_train_and_legacy_nesting_cannot_land() {
    let s = Suite::new();
    let inner = s.ready("fix-one", 10, SHA, &[]);
    let leaf = s.ready("fix-one", 11, HEAD2, &[]);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10\n");
    let outer = s.order("fix-two", &[]).slot();
    assert_eq!(s.attach(outer, 20).code, 0);
    let refused = s.train(
        Some(ANN),
        "add",
        &["--slot", &inner.to_string(), "--carried", &leaf.to_string()],
    );
    assert!(refused.error().contains("a train never carries a train"));
    assert!(train_of_pr(&s.db(), KEY, REPO, 10).unwrap().is_none());

    let db = s.db();
    db.tx(|_| {
        db.conn().execute(
            "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts)
             VALUES (?1,lower(?2),'main',?3,'live',10,?4,?5,?5)",
            rusqlite::params![KEY, REPO, ANN, inner, T0],
        )?;
        let train_id = db.conn().last_insert_rowid();
        db.conn().execute(
            "INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
             VALUES (?1,lower(?2),?3,?4,1,?5,?6)",
            rusqlite::params![KEY, REPO, train_id, leaf, HEAD2, T0],
        )?;
        Ok::<_, overlord_core::Error>(())
    }).unwrap();
    let refused = s.update(outer, &["--ready"]);
    assert!(refused.error().contains("carries another train"));
    let refused = s.update(leaf, &["--hold=true", "--reason", "wait for approval"]);
    assert!(refused.error().contains("rides another train"));
}

#[test]
fn train_add_wrong_repo_preserves_carried_slot() {
    let s = Suite::new();
    let db = s.db();
    let other = ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: "acme/dotfiles",
            base: "main",
            pr: 10,
            slug: "fix-one",
            session: ANN,
            head: SHA,
        },
        T0,
    );
    s.pr("acme/dotfiles", 10, "OPEN", "main", SHA);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    s.pr(REPO, 20, "OPEN", "main", HEAD20);
    let train_slot = s.order("fix-two", &["--depends", "1"]).slot();
    assert_eq!(s.attach(train_slot, 20).code, 0);
    let train_slot = s.slot(2);
    s.gh.after_pr_read(REPO, 10, || panic!("read the colliding PR"));

    let refused = s.train(Some(ORCH), "add", &["--slot", "2", "--carried", "1"]);
    assert!(
        refused
            .error()
            .contains("a train carries slots of its own repository"),
        "{}",
        refused.out
    );
    assert_eq!(s.slot(1), other);
    assert_eq!(s.slot(2), train_slot);
    assert!(train_of_pr(&db, KEY, REPO, 20).unwrap().is_none());
    assert_eq!(active_members(&db, KEY).unwrap(), []);
    assert_eq!(count_events(&db, KEY, 1, "head-moved").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 1, "carried").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 2, "dependency-waived").unwrap(), 0);
}

#[test]
fn train_add_rechecks_train_after_read() {
    let s = Suite::new();
    assert_eq!(s.attach_train_carrying("#10").code, 0);
    let slot = s.ready("fix-one", 11, HEAD2, &[]);
    s.pr(REPO, 11, "OPEN", "main", HEAD3);
    let before = s.slot(slot);
    let db = s.db();
    let train = train_of_pr(&db, KEY, REPO, 20).unwrap().unwrap();
    s.gh.after_pr_read(REPO, 11, move || {
        end_train(&db, KEY, train.id, "concurrent end", T0 + 1.0).unwrap();
    });

    let refused = s.train(Some(ANN), "add", &["--slot", "2", "--carried", "3"]);
    assert!(refused.error().contains("is ended"), "{}", refused.out);
    let db = s.db();
    assert_eq!(active_members(&db, KEY).unwrap(), []);
    assert_eq!(s.slot(slot), before);
    assert_eq!(count_events(&db, KEY, slot, "carried").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, slot, "carried-head").unwrap(), 0);
}

#[test]
fn train_add_refuses_a_declaration_ended_during_pr_read() {
    let s = Suite::new();
    let declared = s.declared_by_ann(&["1"]);
    let id = declared.json()["id"].as_i64().unwrap();
    let slot = s.slot(2);
    let db = s.db();
    s.gh.after_pr_read(REPO, 11, move || {
        end_train(&db, KEY, id, "concurrent end", T0 + 1.0).unwrap();
    });

    let refused = s.train(
        Some(ANN),
        "add",
        &["--id", &id.to_string(), "--carried", "2"],
    );
    assert!(refused.error().contains("is ended"), "{}", refused.out);
    assert_eq!(active_members(&s.db(), KEY).unwrap(), []);
    assert_eq!(s.slot(2), slot);
    assert_eq!(count_events(&s.db(), KEY, 2, "carried").unwrap(), 0);
}

#[test]
fn train_add_rechecks_the_carriage_revision_after_read() {
    let s = Suite::new();
    let carried = s.ready("fix-one", 10, SHA, &[]);
    s.pr(REPO, 20, "OPEN", "main", HEAD20);
    let train_slot = s.order("fix-two", &["--depends", "1"]).slot();
    assert_eq!(s.attach(train_slot, 20).code, 0);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let train_slot = s.slot(2);
    let db = s.db();
    s.gh.after_pr_read(REPO, 10, move || {
        refresh(
            &db,
            KEY,
            carried,
            &Update {
                head: Some(HEAD3.to_owned()),
                ..Update::default()
            },
            T0 + 1.0,
        )
        .unwrap();
    });

    let refused = s.train(Some(ANN), "add", &["--slot", "2", "--carried", "1"]);
    assert!(
        refused.error().contains("slot #1 changed"),
        "{}",
        refused.out
    );
    let db = s.db();
    assert!(train_of_pr(&db, KEY, REPO, 20).unwrap().is_none());
    assert_eq!(active_members(&db, KEY).unwrap(), []);
    assert_eq!(s.slot(1).head_sha, HEAD3);
    assert_eq!(s.slot(2), train_slot);
    assert_eq!(count_events(&db, KEY, 1, "carried").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 1, "carried-head").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 2, "dependency-waived").unwrap(), 0);
}

#[test]
fn train_drop_rechecks_carriage_after_read() {
    let s = Suite::new();
    assert_eq!(s.attach_train_carrying("#10").code, 0);
    s.ready("fix-one", 11, HEAD2, &[]);
    let added = s.train(Some(ANN), "add", &["--slot", "2", "--carried", "3"]);
    assert_eq!(added.code, 0, "{} {}", added.out, added.err);
    let db = s.db();
    let train = train_of_pr(&db, KEY, REPO, 20).unwrap().unwrap();
    s.gh.after_pr_read(REPO, 20, move || {
        crate::merge::train::drop_carried(&db, KEY, &train, 1, "concurrent drop", T0 + 1.0)
            .unwrap();
    });

    let refused = s.train(
        Some(ORCH),
        "drop",
        &["--slot", "2", "--carried", "1", "--note", "late drop"],
    );
    assert!(
        refused.error().contains("slot #1 changed"),
        "{}",
        refused.out
    );
    assert_eq!(s.slot(1).note.as_deref(), Some("concurrent drop"));
    assert_eq!(
        count_events(&s.db(), KEY, 1, "dropped-from-train").unwrap(),
        1
    );
}

#[test]
fn explicit_train_end_preserves_members_of_merged_pr() {
    let s = Suite::new();
    assert_eq!(s.attach_train_carrying("#10").code, 0);
    let db = s.db();
    let train = train_of_pr(&db, KEY, REPO, 20).unwrap().unwrap();
    let members = active_members(&db, KEY).unwrap();
    let carriage = s.slot(1);
    let args = ["--slot", "2", "--note", "stop"];
    s.pr(REPO, 20, "MERGED", "main", HEAD20);

    let merged = s.train(Some(ORCH), "end", &args);
    assert!(
        merged.error().contains("already merged on GitHub"),
        "{}",
        merged.out
    );
    assert!(lock(&s.gh.views).remove(&format!("{STORED}#20")).is_some());
    let unavailable = s.train(Some(ORCH), "end", &args);
    assert_eq!(unavailable.code, 1, "{}", unavailable.out);

    assert_eq!(train_of_pr(&db, KEY, REPO, 20).unwrap(), Some(train));
    assert_eq!(active_members(&db, KEY).unwrap(), members);
    assert_eq!(s.slot(1), carriage);
    assert_eq!(count_events(&db, KEY, 1, "train-ended").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, 2, "train-ended").unwrap(), 0);

    s.pr(REPO, 20, "CLOSED", "main", HEAD20);
    let ended = s.train(Some(ORCH), "end", &args);
    assert_eq!(ended.json()["state"], "ended");
    assert_eq!(active_members(&db, KEY).unwrap(), []);
}

#[test]
fn explicit_train_end_rechecks_driver_after_read() {
    let s = Suite::new();
    assert_eq!(s.attach_train_carrying("#10").code, 0);
    let db = s.db();
    let train = train_of_pr(&db, KEY, REPO, 20).unwrap().unwrap();
    let members = active_members(&db, KEY).unwrap();
    s.gh.after_pr_read(REPO, 20, move || {
        db.tx(|_| crate::merge::train::rename_driver_in(&db, KEY, ANN, REV, "renamed", T0 + 1.0))
            .unwrap();
    });

    let refused = s.train(Some(ANN), "end", &["--slot", "2", "--note", "stop"]);
    assert!(
        refused
            .error()
            .contains("is changed by its own session (Rev)"),
        "{}",
        refused.out
    );
    let db = s.db();
    let current = train_of_pr(&db, KEY, REPO, 20).unwrap().unwrap();
    assert_eq!(current.id, train.id);
    assert_eq!(current.driver, REV);
    assert_eq!(active_members(&db, KEY).unwrap(), members);
    assert_eq!(count_events(&db, KEY, 1, "train-ended").unwrap(), 0);

    let ended = s.train(Some(REV), "end", &["--slot", "2", "--note", "stop"]);
    assert_eq!(ended.json()["state"], "ended");
}

#[test]
fn a_train_carries_only_pull_requests_whose_sessions_ordered_a_slot_for_them() {
    let s = Suite::new();
    let unknown = s.attach_train_carrying("#10, #13");
    assert_eq!(unknown.code, 1, "{}", unknown.out);
    assert!(
        unknown.error().contains(&format!(
            "{STORED}#13 has no slot: a train carries slots whose sessions ordered them"
        )),
        "{}",
        unknown.out
    );
    assert_eq!(
        s.riders()[0],
        (1, None),
        "nothing is carried by a refused train"
    );
}

#[test]
fn a_cancelled_slot_is_not_carried_by_a_train() {
    let s = Suite::new();
    s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.cancel(1).json()["state"], "cancelled");
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10\n");
    let slot = s.order("fix-two", &[]).slot();
    let train = s.attach(slot, 20);
    assert!(
        train.error().contains(&format!("{STORED}#10 has no slot")),
        "{}",
        train.out
    );
}

#[test]
fn a_called_slot_is_not_carried() {
    let s = Suite::new();
    let called = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.call(called).code, 0);
    s.pr_body(
        REPO,
        20,
        "OPEN",
        "main",
        HEAD20,
        "Ticket: fix-two\nCarries #10\n",
    );
    let train_slot = s.order("fix-two", &[]).slot();

    let carries_called = s.attach(train_slot, 20);
    assert_eq!(carries_called.code, 1, "{}", carries_called.out);
    assert!(
        carries_called
            .error()
            .contains("slot #1 is called: it merges on its own call; the orchestrator revokes the call before a train carries it"),
        "{}",
        carries_called.out
    );
}

#[test]
fn a_carried_slot_is_never_called_and_cancelling_it_takes_it_off_its_train() {
    let s = Suite::new();
    let train = s.attach_train_carrying("#10");
    assert_eq!(train.code, 0, "{} {}", train.out, train.err);
    assert_eq!(s.riders(), [(1, Some(20)), (2, None)]);
    let revoked = s.merge(Some(MAIN), "revoke", &["--slot", "1", "--reason", "red"]);
    assert_eq!(revoked.code, 1, "{}", revoked.out);
    assert!(
        revoked.error().contains("only a called slot is revoked"),
        "{}",
        revoked.out
    );
    let called = s.call(1);
    assert!(
        called.error().contains("rides a merge train"),
        "{}",
        called.out
    );
    let cancelled = s.cancel(1);
    assert_eq!(cancelled.code, 0, "{}", cancelled.out);
    assert_eq!(s.riders(), [(2, None)]);
    assert_eq!(s.states(), [(2, "preparing".to_owned())]);
}

impl Suite {
    /// Ann's `fix-one` slots #1 (#10) and #2 (#11) ready, then `merge train declare` as Ann on the lane carrying
    /// `carried`.
    fn declared_by_ann(&self, carried: &[&str]) -> Ran {
        for (pr, head) in [(10, SHA), (11, HEAD2)] {
            self.ready("fix-one", pr, head, &[]);
        }
        let mut args = vec!["--repo", REPO];
        for slot in carried {
            args.extend(["--slots", slot]);
        }
        self.train(Some(ANN), "declare", &args)
    }
}

#[test]
fn a_declared_train_shows_as_assembling_with_its_slots_before_it_has_a_pull_request() {
    let s = Suite::new();
    let declared = s.declared_by_ann(&["1", "2"]);
    assert_eq!(declared.code, 0, "{} {}", declared.out, declared.err);
    let train = declared.json();
    assert_eq!(
        (
            &train["state"],
            &train["pr"],
            &train["driver"],
            &train["carries"]
        ),
        (
            &json!("assembling"),
            &Value::Null,
            &json!(ANN),
            &json!([1, 2])
        )
    );
    // `merge status` names the train, and says each carried slot rides it.
    let text = s.run_as(None, &["merge", "status", "--project", KEY]);
    assert!(
        text.out.contains("train (assembling) assembling"),
        "{}",
        text.out
    );
    assert!(text.out.contains("carrying #1, #2"), "{}", text.out);
    assert!(
        text.out.contains("in merge train (assembling)"),
        "{}",
        text.out
    );
    // A carried slot is called nothing of its own.
    let refused = s.call(1);
    assert!(
        refused.error().contains("rides a merge train"),
        "{}",
        refused.out
    );
}

#[test]
fn a_declared_train_nobody_will_finish_is_ended_and_what_it_carried_is_ready_on_its_own() {
    let s = Suite::new();
    let declared = s.declared_by_ann(&["1", "2"]);
    let id = declared.json()["id"].to_string();
    let refused = s.train(Some(REV), "end", &["--id", &id, "--note", "gone"]);
    assert!(
        refused.error().contains("is changed by its own session"),
        "{}",
        refused.out
    );
    let ended = s.train(Some(ORCH), "end", &["--id", &id, "--note", "Ann is gone"]);
    assert_eq!(ended.code, 0, "{} {}", ended.out, ended.err);
    assert_eq!(ended.json()["state"], "ended");
    assert_eq!(s.riders(), [(1, None), (2, None)]);
    assert_eq!(
        s.states(),
        [(1, "ready".to_owned()), (2, "ready".to_owned())]
    );
    let told = s.told_to(ANN).join("\n");
    assert!(told.contains("which Orch ended: Ann is gone"), "{told}");
    // The lane is free for a new declaration.
    assert_eq!(
        s.train(Some(ANN), "declare", &["--repo", REPO, "--slots", "1"])
            .code,
        0
    );
}
