//! A merge train built from a pull request whose body names what it carries: one self-review and one call for every slot it
//! carries.

use super::*;

impl Suite {
    /// Ann's slots #1 (`fix-one` #10), #2 (`fix-one` #11) and #3 (`fix-two` #12) ready, then slot #4 (`fix-two`)
    /// attached to train #20, whose body carries all three.
    pub(super) fn train_of_three(&self) -> Ran {
        for (slug, pr, head) in [
            ("fix-one", 10, SHA),
            ("fix-one", 11, HEAD2),
            ("fix-two", 12, HEAD3),
        ] {
            self.ready(slug, pr, head, &[]);
        }
        self.pr_body(
            REPO,
            20,
            "OPEN",
            "main",
            HEAD20,
            "One train.\n\nCarries #10, #11, #12\n",
        );
        let slot = self.order("fix-two", &[]).slot();
        assert_eq!(slot, 4);
        self.attach(slot, 20)
    }

    /// `(slot, the train pull request that carries it)` of every live slot.
    pub(super) fn riders(&self) -> Vec<(i64, Option<i64>)> {
        self.board()
            .iter()
            .map(|s| (s["slot"].as_i64().unwrap(), s["carried_by"].as_i64()))
            .collect()
    }
}

#[test]
fn a_train_attach_carries_the_slots_its_body_names_and_one_call_merges_them_all() {
    let s = Suite::new();
    let train = s.train_of_three();
    assert_eq!(train.code, 0, "{} {}", train.out, train.err);
    assert_eq!(train.json()["carries"], json!([10, 11, 12]));
    // Each carried slot keeps its own state, and rides the train.
    assert_eq!(
        s.riders(),
        [(1, Some(20)), (2, Some(20)), (3, Some(20)), (4, None)]
    );
    assert_eq!(
        s.states(),
        [
            (1, "ready".to_owned()),
            (2, "ready".to_owned()),
            (3, "ready".to_owned()),
            (4, "preparing".to_owned())
        ]
    );
    // Each carried session is told, and the orchestrator's notice names the train's carries.
    let told = s.told_to(ANN).join("\n");
    assert!(told.contains("is carried by the merge train"), "{told}");
    let orchestrator = s.told_to(ORCH).join("\n");
    assert!(
        orchestrator.contains("It is a merge train carrying #10, #11, #12"),
        "{orchestrator}"
    );
    // A carried slot is called nothing; the train is called once its own head is self-reviewed.
    let refused = s.call(2);
    assert!(
        refused
            .error()
            .starts_with("slot #2 rides a merge train: the train's own slot is the one called"),
        "{}",
        refused.out
    );
    assert_eq!(s.update(4, &["--ready"]).code, 0);
    s.retitle(REPO, 20, "feat(merge): one train");
    let called = s.call(4);
    assert_eq!(called.code, 0, "{} {}", called.out, called.err);
    assert_eq!(called.json()["state"], "called");
    let status = s.run_as(None, &["merge", "status", "--project", KEY]);
    assert!(
        status.out.contains("train carrying #10, #11, #12"),
        "{}",
        status.out
    );
    assert!(status.out.contains("carried by #20"), "{}", status.out);
}

#[test]
fn a_dropped_slot_is_ready_again_on_its_own_head_and_goes_back_on_by_the_train_s_session_or_the_orchestrator_alone()
 {
    let s = Suite::new();
    assert_eq!(s.train_of_three().code, 0);
    let drop = |who: &str, carried: &str| {
        s.train(
            Some(who),
            "drop",
            &[
                "--slot",
                "4",
                "--carried",
                carried,
                "--note",
                "its gate fails on the train",
            ],
        )
    };
    let refused = drop(REV, "2");
    assert!(
        refused.error().contains("is changed by its own session"),
        "{}",
        refused.out
    );
    let dropped = drop(ORCH, "2");
    assert_eq!(dropped.code, 0, "{} {}", dropped.out, dropped.err);
    assert_eq!(dropped.json()["state"], "ready");
    assert_eq!(
        s.riders(),
        [(1, Some(20)), (2, None), (3, Some(20)), (4, None)]
    );
    // The dropped slot's session and the train's are told; an attach of the train again leaves it out.
    let told = s.told_to(ANN).join("\n");
    assert!(told.contains("was dropped from the merge train"), "{told}");
    assert!(told.contains("It is ready again on its own head"), "{told}");
    assert!(
        told.contains("Remove its commits from the train branch"),
        "{told}"
    );
    let again = s.attach(4, 20);
    assert_eq!(again.json()["carries"], json!([10, 12]));
    // Dropped again, or never carried: refused. The train's session may drop too, and the orchestrator hears of it.
    assert!(drop(ORCH, "2").error().contains("is not carried by"));
    let by_session = drop(ANN, "1");
    assert_eq!(by_session.code, 0, "{} {}", by_session.out, by_session.err);
    let orchestrator = s.told_to(ORCH).join("\n");
    assert!(
        orchestrator.contains("dropped slot #1 from the train"),
        "{orchestrator}"
    );
    let last = drop(ANN, "3");
    assert!(
        last.error().contains("end the train instead"),
        "{}",
        last.out
    );
    // `merge train add` puts it back, behind what the train still carries.
    let added = s.train(Some(ORCH), "add", &["--slot", "4", "--carried", "2"]);
    assert_eq!(added.code, 0, "{} {}", added.out, added.err);
    assert_eq!(added.json()["carries"], json!([3, 2]));
    assert_eq!(s.riders()[1], (2, Some(20)));
}

#[test]
fn dropping_a_preparing_member_reports_its_actual_state_to_its_owner_and_the_orchestrator() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let member = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(member, 10).json()["state"], "preparing");
    s.ready("fix-two", 11, HEAD2, &[]);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #11\n");
    let train = s.order("fix-two", &[]).slot();
    assert_eq!(s.attach(train, 20).json()["carries"], json!([10, 11]));

    let dropped = s.train(
        Some(ANN),
        "drop",
        &[
            "--slot",
            &train.to_string(),
            "--carried",
            &member.to_string(),
            "--note",
            "this car needs more work",
        ],
    );
    assert_eq!(dropped.json()["state"], "preparing");
    for (recipient, phrase) in [
        (ANN, "was dropped from the merge train"),
        (ORCH, "dropped slot #1 from the train"),
    ] {
        let messages = s.told_to(recipient);
        let notice = messages
            .iter()
            .find(|notice| notice.contains(phrase))
            .unwrap();
        assert!(
            notice.contains("It is preparing on its own head"),
            "{notice}"
        );
        assert!(!notice.contains("ready again"), "{notice}");
    }
}

#[test]
fn a_train_is_changed_only_while_github_shows_it_open_and_carries_only_open_pull_requests() {
    let s = Suite::new();
    assert_eq!(s.train_of_three().code, 0);
    s.ready("fix-two", 13, &head(13), &[]);
    s.pr(REPO, 13, "CLOSED", "main", HEAD2);
    let on_train = ["--slot", "4"];
    let closed = s.train(
        Some(ORCH),
        "add",
        &[&on_train[..], &["--carried", "5"]].concat(),
    );
    assert_eq!(
        closed.error(),
        format!("{STORED}#13 is closed: only an open pull request is carried")
    );
    s.pr_body(REPO, 20, "MERGED", "main", HEAD20, "Carries #10, #11, #12");
    let merged = format!(
        "{STORED}#20 is already merged on GitHub: what it carried settles on overlord's next pass"
    );
    let add = s.train(
        Some(ORCH),
        "add",
        &[&on_train[..], &["--carried", "5"]].concat(),
    );
    assert_eq!(add.error(), merged);
    let drop = s.train(
        Some(ORCH),
        "drop",
        &[&on_train[..], &["--carried", "2", "--note", "red"]].concat(),
    );
    assert_eq!(drop.error(), merged);
    assert_eq!(
        s.riders()[..4],
        [(1, Some(20)), (2, Some(20)), (3, Some(20)), (4, None)]
    );
}

#[test]
fn cancelling_a_train_s_slot_gives_what_it_carried_back_ready_on_its_own_heads() {
    let s = Suite::new();
    assert_eq!(s.train_of_three().code, 0);
    let cancelled = s.cancel(4);
    assert_eq!(cancelled.code, 0, "{} {}", cancelled.out, cancelled.err);
    assert_eq!(
        s.riders(),
        [(1, None), (2, None), (3, None)],
        "nothing rides a train that is gone"
    );
    assert_eq!(
        s.states(),
        [
            (1, "ready".to_owned()),
            (2, "ready".to_owned()),
            (3, "ready".to_owned())
        ]
    );
}

#[test]
fn a_train_changed_while_the_host_refuses_notices_still_changes() {
    let s = Suite::new();
    assert_eq!(s.train_of_three().code, 0);
    s.rpc.lock().unwrap().prompt_error = Some("the host is down".to_owned());
    let on_train = ["--slot", "4"];
    let dropped = s.train(
        Some(MAIN),
        "drop",
        &[&on_train[..], &["--carried", "2", "--note", "red"]].concat(),
    );
    assert_eq!(dropped.code, 0, "{} {}", dropped.out, dropped.err);
    let added = s.train(
        Some(MAIN),
        "add",
        &[&on_train[..], &["--carried", "2"]].concat(),
    );
    assert_eq!(added.code, 0, "{} {}", added.out, added.err);
    assert_eq!(added.json()["carries"], json!([1, 3, 2]));
    let cancelled = s.cancel(4);
    assert_eq!(cancelled.code, 0, "{} {}", cancelled.out, cancelled.err);
    assert_eq!(s.riders(), [(1, None), (2, None), (3, None)]);
}

#[test]
fn the_table_row_carries_the_train_its_pull_request_is_in() {
    let s = Suite::new();
    assert_eq!(s.train_of_three().code, 0);
    let db = s.db();
    let train_of = |slug: &str| {
        crate::swarm::table::table_json(&db, KEY, true, T0)
            .unwrap()
            .subjects
            .into_iter()
            .find(|t| t.ticket.slug == slug)
            .unwrap()
            .train
    };
    // fix-one's newest pull request, #11, is carried: it reads its train's id.
    let carried = train_of("fix-one");
    assert!(carried.is_some());
    // fix-two's newest pull request is the train's own, #20: the same id.
    assert_eq!(train_of("fix-two"), carried);
    // A newer pull request no train carries: no train.
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
             VALUES (?1, 'fix-one', lower(?2), 99, 'open', 'branch', 0)",
            rusqlite::params![KEY, REPO],
        )
        .unwrap();
    assert_eq!(train_of("fix-one"), None);
}
