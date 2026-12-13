//! What a merge train and a carried slot refuse, each with the reason the caller is told.

use super::*;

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
fn a_called_slot_and_one_reviewed_changes_are_not_carried() {
    let s = Suite::new();
    let called = s.ready("fix-one", 10, SHA, &[]);
    let changed = s.ready("fix-two", 11, HEAD2, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    assert_eq!(s.call(called).code, 0);
    let verdict = s.verdict(
        MAIN,
        &[
            "--repo",
            REPO,
            "--pr",
            "11",
            "--sha",
            HEAD2,
            "--changes",
            "--note",
            "broken",
        ],
    );
    assert_eq!(verdict.code, 0, "{}", verdict.err);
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
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #11\n");
    let carries_changes = s.attach(train_slot, 20);
    assert!(
        carries_changes.error().contains(&format!(
            "slot #{changed}: its review found changes on 2222222"
        )),
        "{}",
        carries_changes.out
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
    assert_eq!(s.approve(MAIN, SHA).code, 0);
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
    assert_eq!(s.approve(MAIN, SHA).code, 0);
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
