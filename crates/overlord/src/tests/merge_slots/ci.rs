//! `merge update --ready` and the checks of the attached head: refused while one is red or running, over a logged
//! `ci_override` otherwise.

use super::*;

use crate::locks::lock;
use crate::merge::slots::count_events;

impl Suite {
    /// What `gh pr view` shows of `REPO#pr`'s checks from now on, `(name, state)` each; a `PENDING` state is a
    /// running check. Every `detailsUrl` links off Actions, so no log is read.
    fn checks(&self, pr: i64, checks: &[(&str, &str)]) {
        let rollup: Vec<Value> = checks
            .iter()
            .map(|(name, state)| {
                json!({
                    "name": name,
                    "status": if *state == "PENDING" { "IN_PROGRESS" } else { "COMPLETED" },
                    "conclusion": (*state != "PENDING").then_some(*state),
                    "detailsUrl": "https://ci.example/repos/1/pipeline/7",
                })
            })
            .collect();
        let mut views = lock(&self.gh.views);
        let view = views
            .get_mut(&format!("{}#{pr}", REPO.to_lowercase()))
            .expect("`pr` first");
        view["statusCheckRollup"] = json!(rollup);
    }

    /// Slot of `fix-one` attached to `REPO#10` on `SHA`, preparing.
    fn preparing(&self) -> i64 {
        self.pr(REPO, 10, "OPEN", "main", SHA);
        let slot = self.order("fix-one", &[]).slot();
        assert_eq!(self.attach(slot, 10).code, 0);
        slot
    }
}

#[test]
fn ready_is_refused_while_a_check_is_red_and_names_each_failed_check_with_its_link() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(
        10,
        &[
            ("pr / rust", "FAILURE"),
            ("pr / web", "ERROR"),
            ("pr / leaks", "SUCCESS"),
        ],
    );

    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with("slot #1 is not ready: CI is red on 1111111: "),
        "{error}"
    );
    assert!(
        error.contains("rust (https://ci.example/repos/1/pipeline/7)")
            && error.contains("web (https://ci.example/repos/1/pipeline/7)"),
        "{error}"
    );
    assert!(
        !error.contains("macos"),
        "a green check is not named: {error}"
    );
    assert!(
        error.contains("fix it, push") || error.contains("fix it"),
        "{error}"
    );
    assert!(error.contains("`ci_override`"), "{error}");
    assert_eq!(s.slot(slot).state.as_str(), "preparing");

    s.checks(
        10,
        &[
            ("pr / rust", "SUCCESS"),
            ("pr / web", "SUCCESS"),
            ("pr / leaks", "SUCCESS"),
        ],
    );
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(ready.json()["state"], "ready");
}

#[test]
fn ready_is_refused_while_a_check_still_runs() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "PENDING"), ("pr / web", "SUCCESS")]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("CI is still running on 1111111: rust ("),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

#[test]
fn an_ignored_check_neither_refuses_ready_nor_needs_an_override() {
    let s = Suite::new();
    crate::store::stored::store_value(&s.db(), KEY, "merge.ignored-checks", "pr / docs-*", T0)
        .unwrap();
    let slot = s.preparing();
    s.checks(
        10,
        &[("pr / rust", "SUCCESS"), ("pr / docs-preview", "PENDING")],
    );
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

/// overlord#310, 18/12: slot #801 was marked ready on c4013d8, a head no Actions run ever built (only écluse's queued
/// suite on it), because a head with no check passed the gate.
#[test]
fn a_head_no_check_ran_on_is_refused_and_ecluses_own_suite_does_not_count_as_one() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("écluse", "PENDING")]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with("slot #1 is not ready: no check ran on 1111111"),
        "{error}"
    );
    assert!(error.contains("git commit --allow-empty"), "{error}");
    assert_eq!(s.slot(slot).state.as_str(), "preparing");

    s.checks(10, &[("écluse", "PENDING"), ("pr / rust", "SUCCESS")]);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

#[test]
fn a_waiting_ecluse_check_is_no_check_but_a_red_one_refuses_ready() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("écluse", "NEUTRAL")]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .starts_with("slot #1 is not ready: no check ran on 1111111"),
        "{}",
        refused.error()
    );

    s.checks(10, &[("écluse", "FAILURE"), ("pr / rust", "SUCCESS")]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .starts_with("slot #1 is not ready: CI is red on 1111111: écluse ("),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");

    s.checks(10, &[("écluse", "NEUTRAL"), ("pr / rust", "SUCCESS")]);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

#[test]
fn a_check_run_github_reports_in_progress_but_concluded_green_lets_the_head_ready() {
    let s = Suite::new();
    let slot = s.preparing();
    let mut views = lock(&s.gh.views);
    views
        .get_mut(&format!("{}#10", REPO.to_lowercase()))
        .expect("`pr` first")["statusCheckRollup"] = json!([{
        "name": "pr / rust",
        "status": "IN_PROGRESS",
        "conclusion": "SUCCESS",
        "startedAt": "2026-12-18T10:00:00Z",
        "completedAt": "2026-12-18T10:12:00Z",
    }]);
    drop(views);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(ready.json()["state"], "ready");
}

#[test]
fn ready_is_refused_until_every_check_the_base_requires_reported_green() {
    let s = Suite::new();
    lock(&s.gh.required).insert(
        REPO.to_lowercase(),
        vec!["pr / rust".to_owned(), "pr / web".to_owned()],
    );
    let slot = s.preparing();
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with(
            "slot #1 is not ready: the checks main requires never reported on 1111111: pr / web."
        ),
        "{error}"
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");

    s.checks(10, &[("pr / rust", "SUCCESS"), ("pr / web", "SUCCESS")]);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(ready.json()["state"], "ready");
}

#[test]
fn ready_is_refused_on_a_head_that_conflicts_with_its_base_with_the_rebase_to_do() {
    let s = Suite::new();
    let slot = s.preparing();
    lock(&s.gh.views)
        .get_mut(&format!("{}#10", REPO.to_lowercase()))
        .unwrap()["mergeable"] = json!("CONFLICTING");
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with("slot #1 is not ready: 1111111 conflicts with main. Rebase onto main:"),
        "{error}"
    );
    assert!(error.contains("git rebase origin/main"), "{error}");
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

/// Les-Sherpas/sherpas-gitops, 19/12: a repository with no workflow, no required check and no check on its base never
/// shows a check on a pull request, so its slots could never be ready.
#[test]
fn a_head_no_check_ran_on_goes_ready_where_the_repository_runs_no_ci_and_the_board_says_so() {
    let s = Suite::new();
    lock(&s.gh.no_ci).insert(REPO.to_lowercase());
    let slot = s.preparing();
    s.checks(10, &[]);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    let shown = ready.json();
    assert_eq!(shown["state"], "ready");
    assert_eq!(shown["no_ci"], true);
    assert_eq!(count_events(&s.db(), KEY, slot, "no-ci").unwrap(), 1);
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 0);
    assert_eq!(s.board()[0]["no_ci"], true);
}

#[test]
fn a_repository_that_runs_no_ci_still_refuses_a_head_its_base_requires_a_check_on() {
    let s = Suite::new();
    lock(&s.gh.no_ci).insert(REPO.to_lowercase());
    lock(&s.gh.required).insert(REPO.to_lowercase(), vec!["pr / rust".to_owned()]);
    let slot = s.preparing();
    s.checks(10, &[]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("never reported on 1111111: pr / rust"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

#[test]
fn a_ci_override_naming_why_covers_a_head_no_check_ran_on_and_is_logged_and_told() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[]);
    let ready = s.update(
        slot,
        &[
            "--ready",
            "--ci-override",
            "no workflow runs on docs/ paths",
        ],
    );
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    let shown = ready.json();
    assert_eq!(shown["state"], "ready");
    assert_eq!(shown["ci_override"], "no workflow runs on docs/ paths");
    assert_eq!(shown["no_ci"], false);
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 1);
    let ci = crate::merge::ci::slot_ci(&s.db(), KEY, slot)
        .unwrap()
        .unwrap();
    assert!(ci.covers_no_checks_on(SHA), "{ci:?}");
    for who in [ORCH, MAIN] {
        let told: Vec<String> = s
            .told_to(who)
            .into_iter()
            .filter(|t| t.contains("over its CI"))
            .collect();
        assert_eq!(told.len(), 1, "{who}: {told:?}");
        assert!(
            told[0].contains("no workflow runs on docs/ paths")
                && told[0].contains("no check ran on 1111111"),
            "{who}: {}",
            told[0]
        );
    }
}

#[test]
fn a_ci_override_marks_the_slot_ready_logs_its_reason_and_tells_the_main_session_and_the_orchestrator()
 {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "FAILURE")]);

    let ready = s.update(
        slot,
        &["--ready", "--ci-override", "the oasdiff job is poisoned"],
    );
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    let shown = ready.json();
    assert_eq!(shown["state"], "ready");
    assert_eq!(shown["ci_override"], "the oasdiff job is poisoned");
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 1);
    assert_eq!(s.board()[0]["ci_override"], "the oasdiff job is poisoned");

    for who in [ORCH, MAIN] {
        let told: Vec<String> = s
            .told_to(who)
            .into_iter()
            .filter(|t| t.contains("over its CI"))
            .collect();
        assert_eq!(told.len(), 1, "{who}: {told:?}");
        assert!(
            told[0].contains("the oasdiff job is poisoned") && told[0].contains("rust"),
            "{who}: {}",
            told[0]
        );
    }
}

#[test]
fn a_ci_override_over_a_red_check_marks_that_head_as_overridden() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "FAILURE")]);
    let ready = s.update(
        slot,
        &[
            "--ready",
            "--ci-override",
            "the base's oasdiff fails on main",
        ],
    );
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    let ci = crate::merge::ci::slot_ci(&s.db(), KEY, slot)
        .unwrap()
        .unwrap();
    assert_eq!(ci.covered_on(SHA), ["rust"]);
    assert!(ci.covered_on(HEAD2).is_empty(), "a new head is gated again");
}

#[test]
fn a_ci_override_is_refused_while_a_check_still_runs_even_beside_a_red_one() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "FAILURE"), ("pr / web", "PENDING")]);
    let refused = s.update(
        slot,
        &["--ready", "--ci-override", "the oasdiff job is poisoned"],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("CI is still running on 1111111: web (")
            && refused
                .error()
                .contains("`ci_override` covers only checks that already failed"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 0);

    // Every check finished: the override covers the red one.
    s.checks(10, &[("pr / rust", "FAILURE"), ("pr / web", "SUCCESS")]);
    let ready = s.update(
        slot,
        &["--ready", "--ci-override", "the oasdiff job is poisoned"],
    );
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

#[test]
fn a_ci_override_on_a_green_head_is_not_logged_and_without_ready_it_is_refused() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "SUCCESS")]);
    let ready = s.update(slot, &["--ready", "--ci-override", "just in case"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 0);
    assert!(s.told_to(ORCH).iter().all(|t| !t.contains("over its CI")));

    let alone = s.update(slot, &["--ci-override", "why"]);
    assert_eq!(alone.code, 1);
    assert!(
        alone.error().starts_with("--ci-override goes with --ready"),
        "{}",
        alone.error()
    );
}

#[test]
fn an_unreadable_pull_request_refuses_ready_rather_than_guessing_green() {
    let s = Suite::new();
    let slot = s.preparing();
    s.gh.views.lock().unwrap().clear();
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("its pull request's checks cannot be read"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

impl Suite {
    /// `merge update --slot <slot> --ready` as Ann, with no self-review recorded for it.
    fn ready_unreviewed(&self, slot: i64) -> Ran {
        self.merge(
            Some(ANN),
            "update",
            &["--slot", &slot.to_string(), "--ready"],
        )
    }

    /// `merge review` of `head` on `slot` as Ann, `findings` left open.
    fn review(&self, slot: i64, head: &str, findings: &str) -> Ran {
        self.merge(
            Some(ANN),
            "review",
            &[
                "--slot",
                &slot.to_string(),
                "--tool",
                "omp-review",
                "--head",
                head,
                "--findings",
                findings,
                "--summary",
                "checked it",
            ],
        )
    }
}

#[test]
fn ready_needs_green_checks_and_a_self_review_of_the_exact_head() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "SUCCESS")]);

    let none = s.ready_unreviewed(slot);
    assert_eq!(none.code, 1, "{}", none.out);
    assert!(
        none.error()
            .starts_with("slot #1: no owner review on 1111111")
            && none.error().contains("`merge_review`"),
        "{}",
        none.error()
    );

    s.db()
        .conn()
        .execute(
            "INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
             VALUES (?1, lower(?2), 10, ?3, 'omp-review', 0, 'old daemon verdict', 'overlord', ?4)",
            rusqlite::params![KEY, REPO, SHA, T0 + 500.0],
        )
        .unwrap();
    let daemon = s.ready_unreviewed(slot);
    assert_eq!(daemon.code, 1, "{}", daemon.out);
    assert!(daemon.error().contains("no owner review on 1111111"));

    let open = s.review(slot, SHA, "2");
    assert_eq!(open.code, 0, "{}{}", open.out, open.err);
    assert_eq!(open.json()["self_review"]["findings"], 2);
    let left = s.ready_unreviewed(slot);
    assert!(
        left.error()
            .starts_with("slot #1: the review on 1111111 (by ")
            && left
                .error()
                .contains(") left 2 findings open: fix them and push"),
        "{}",
        left.error()
    );

    let clean = s.merge(
        Some(ANN),
        "review",
        &[
            "--slot",
            &slot.to_string(),
            "--tool",
            "ocr",
            "--head",
            SHA,
            "--findings",
            "0",
            "--summary",
            "delegate verdict; findings resolved",
        ],
    );
    assert_eq!(clean.code, 0, "{}{}", clean.out, clean.err);
    assert_eq!(clean.json()["self_review"]["tool"], "ocr");
    let ready = s.ready_unreviewed(slot);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(ready.json()["state"], "ready");
    assert_eq!(count_events(&s.db(), KEY, slot, "self-review").unwrap(), 2);
}

#[test]
fn a_new_owner_review_with_findings_invalidates_ready_and_called_slots() {
    for call in [false, true] {
        let s = Suite::new();
        let slot = s.preparing();
        s.checks(10, &[("pr / rust", "FAILURE")]);
        let ready = s.update(slot, &["--ready", "--ci-override", "known base failure"]);
        assert_eq!(ready.json()["state"], "ready");
        if call {
            let called = s.call(slot);
            assert_eq!(called.json()["state"], "called");
        }

        let review = s.review(slot, SHA, "1");
        assert_eq!(review.code, 0, "{}{}", review.out, review.err);
        let current = s.slot(slot);
        assert_eq!(current.state.as_str(), "preparing");
        assert_eq!(current.head_sha, SHA);
        assert_eq!(current.called_ts, None);
        assert_eq!(current.expires_ts, None);
        assert_eq!(
            count_events(&s.db(), KEY, slot, "owner-review-required").unwrap(),
            1
        );
        let ci = crate::merge::ci::slot_ci(&s.db(), KEY, slot)
            .unwrap()
            .unwrap();
        assert_eq!(ci.covered_on(SHA), ["rust"]);
        assert!(
            s.call(slot).error().contains("only a ready slot is called"),
            "the slot must not be callable after an open finding"
        );
    }
}

#[test]
fn a_review_started_on_an_old_head_does_not_invalidate_the_new_head() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let old = s.slot(slot);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let ready = s.update(slot, &["--head", HEAD2, "--ready"]);
    assert_eq!(ready.json()["state"], "ready");

    record_self_review(
        &s.db(),
        KEY,
        &old,
        &NewSelfReview {
            sha: SHA,
            tool: ReviewTool::OmpReview,
            findings: 1,
            summary: "review started before the push",
            session: ANN,
        },
        T0 + 1.0,
    )
    .unwrap();

    let current = s.slot(slot);
    assert_eq!(current.state.as_str(), "ready");
    assert_eq!(current.head_sha, HEAD2);
}

#[test]
fn manual_ready_requires_the_checked_head() {
    let s = Suite::new();
    let slot = s.preparing();
    assert_eq!(s.review(slot, SHA, "0").code, 0);
    let before = s.slot(slot);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);

    let green = s.ready_unreviewed(slot);
    assert!(
        green.error().contains("checks are on 2222222, not 1111111"),
        "{}",
        green.out
    );
    s.checks(10, &[("pr / rust", "FAILURE")]);
    let overridden = s.merge(
        Some(ANN),
        "update",
        &[
            "--slot",
            &slot.to_string(),
            "--ready",
            "--ci-override",
            "outage",
        ],
    );
    assert!(
        overridden
            .error()
            .contains("checks are on 2222222, not 1111111"),
        "{}",
        overridden.out
    );

    let db = s.db();
    assert_eq!(s.slot(slot), before);
    assert_eq!(count_events(&db, KEY, slot, "ready").unwrap(), 0);
    assert_eq!(count_events(&db, KEY, slot, "ci-override").unwrap(), 0);
}

#[test]
fn manual_ready_rechecks_the_local_head_after_github_read() {
    use crate::merge::slots::{Update, refresh};

    let s = Suite::new();
    let slot = s.preparing();
    s.self_reviewed(slot, HEAD2);
    let db = s.db();
    s.gh.after_pr_read(REPO, 10, move || {
        refresh(
            &db,
            KEY,
            slot,
            &Update {
                head: Some(HEAD2.to_owned()),
                ..Update::default()
            },
            T0 + 1.0,
        )
        .unwrap();
    });

    let ready = s.ready_unreviewed(slot);
    assert!(
        ready.error().contains("changed while checking readiness"),
        "{}",
        ready.out
    );
    let current = s.slot(slot);
    assert_eq!(current.head_sha, HEAD2);
    assert_eq!(current.state.as_str(), "preparing");
    assert_eq!(count_events(&s.db(), KEY, slot, "ready").unwrap(), 0);
}

#[test]
fn manual_ready_checks_an_explicit_new_head_even_if_the_old_head_was_ready() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    s.self_reviewed(slot, HEAD2);
    s.checks(10, &[("pr / rust", "FAILURE")]);
    let args = ["--slot", "1", "--head", HEAD2, "--ready"];

    let red = s.merge(Some(ANN), "update", &args);
    assert!(red.error().contains("CI is red on 2222222"), "{}", red.out);
    assert_eq!(s.slot(slot).head_sha, SHA);
    assert_eq!(s.slot(slot).state.as_str(), "ready");
    assert_eq!(count_events(&s.db(), KEY, slot, "ready").unwrap(), 1);

    s.checks(10, &[("pr / rust", "SUCCESS")]);
    let green = s.merge(Some(ANN), "update", &args);
    assert_eq!(green.code, 0, "{} {}", green.out, green.err);
    assert_eq!(s.slot(slot).head_sha, HEAD2);
    assert_eq!(s.slot(slot).state.as_str(), "ready");
    assert_eq!(count_events(&s.db(), KEY, slot, "ready").unwrap(), 2);
}

#[test]
fn manual_ready_unchanged_and_metadata_only_updates_need_no_github_read() {
    let s = Suite::new();
    let ready = s.ready("fix-one", 10, SHA, &[]);
    let called = s.ready("fix-two", 11, HEAD2, &[]);
    assert_eq!(s.call(called).code, 0);
    lock(&s.gh.views).clear();

    assert_eq!(s.ready_unreviewed(ready).json()["state"], "ready");
    assert_eq!(s.ready_unreviewed(called).json()["state"], "called");
    let edit = s.update(ready, &["--note", "local edit"]);
    assert_eq!(edit.code, 0, "{} {}", edit.out, edit.err);
    assert_eq!(s.slot(ready).note.as_deref(), Some("local edit"));
    let db = s.db();
    assert_eq!(count_events(&db, KEY, ready, "ready").unwrap(), 1);
    assert_eq!(count_events(&db, KEY, called, "ready").unwrap(), 1);
}

#[test]
fn a_self_review_of_an_older_head_does_not_make_the_new_head_ready() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("pr / rust", "SUCCESS")]);
    assert_eq!(s.review(slot, SHA, "0").code, 0);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    s.checks(10, &[("pr / rust", "SUCCESS")]);
    let moved = s.merge(
        Some(ANN),
        "update",
        &["--slot", &slot.to_string(), "--head", HEAD2, "--ready"],
    );
    assert_eq!(moved.code, 1, "{}", moved.out);
    assert!(
        moved.error().contains("no owner review on 2222222")
            && moved
                .error()
                .contains("the head moved since: the last one was recorded on 1111111"),
        "{}",
        moved.error()
    );
}

#[test]
fn a_red_or_running_check_refuses_ready_even_with_a_self_review() {
    let s = Suite::new();
    let slot = s.preparing();
    assert_eq!(s.review(slot, SHA, "0").code, 0);
    for state in ["FAILURE", "PENDING"] {
        s.checks(10, &[("pr / rust", state)]);
        let refused = s.ready_unreviewed(slot);
        assert_eq!(refused.code, 1, "{state}: {}", refused.out);
        assert!(
            refused.error().starts_with("slot #1 is not ready"),
            "{state}: {}",
            refused.error()
        );
    }
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

#[test]
fn a_review_is_recorded_only_on_the_head_the_slot_holds() {
    let s = Suite::new();
    let slot = s.preparing();
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let other = s.review(slot, HEAD2, "0");
    assert_eq!(other.code, 1, "{}", other.out);
    assert!(
        other.error().contains("is on 1111111, not 2222222"),
        "{}",
        other.error()
    );
    let by_other_session = s.merge(
        Some(REV),
        "review",
        &[
            "--slot",
            "1",
            "--tool",
            "ocr",
            "--head",
            SHA,
            "--findings",
            "0",
            "--summary",
            "x",
        ],
    );
    assert!(
        by_other_session.error().contains("belongs to Ann"),
        "{}",
        by_other_session.error()
    );
}
