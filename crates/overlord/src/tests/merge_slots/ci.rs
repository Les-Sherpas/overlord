//! `merge update --ready` and the checks of the attached head: refused while one is red or running, over a logged
//! `ci_override` otherwise.

use super::*;

use crate::merge::slots::count_events;

impl Suite {
    /// What `gh pr view` shows of `REPO#pr`'s Woodpecker checks from now on, `(workflow, state)` each.
    fn checks(&self, pr: i64, checks: &[(&str, &str)]) {
        let rollup: Vec<Value> = checks
            .iter()
            .map(|(workflow, state)| {
                json!({
                    "context": format!("ci/woodpecker/pr/{workflow}"),
                    "state": state,
                    "targetUrl": format!("https://ci.example/repos/1/pipeline/7/{workflow}"),
                })
            })
            .collect();
        let mut views = self.gh.views.lock().unwrap_or_else(PoisonError::into_inner);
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
            ("linux-rust", "FAILURE"),
            ("linux-web", "ERROR"),
            ("macos-rust", "SUCCESS"),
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
        error.contains("linux-rust (https://ci.example/repos/1/pipeline/7/linux-rust)")
            && error.contains("linux-web (https://ci.example/repos/1/pipeline/7/linux-web)"),
        "{error}"
    );
    assert!(
        !error.contains("macos-rust"),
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
            ("linux-rust", "SUCCESS"),
            ("linux-web", "SUCCESS"),
            ("macos-rust", "SUCCESS"),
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
    s.checks(10, &[("linux-rust", "PENDING"), ("linux-web", "SUCCESS")]);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("CI is still running on 1111111: linux-rust ("),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

#[test]
fn the_ignored_macos_workflows_neither_refuse_ready_nor_need_an_override() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("linux-rust", "SUCCESS"), ("macos-rust", "PENDING")]);
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

#[test]
fn a_head_with_no_check_at_all_may_be_marked_ready() {
    let s = Suite::new();
    let slot = s.preparing();
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
}

#[test]
fn a_ci_override_marks_the_slot_ready_logs_its_reason_and_tells_the_main_session_and_the_orchestrator()
 {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("linux-rust", "FAILURE")]);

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
            told[0].contains("the oasdiff job is poisoned") && told[0].contains("linux-rust"),
            "{who}: {}",
            told[0]
        );
    }
}

#[test]
fn a_ci_override_over_a_red_check_marks_that_head_as_overridden() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("linux-rust", "FAILURE")]);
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
    assert_eq!(ci.covered_on(SHA), ["linux-rust"]);
    assert!(ci.covered_on(HEAD2).is_empty(), "a new head is gated again");
}

#[test]
fn a_ci_override_is_refused_while_a_check_still_runs_even_beside_a_red_one() {
    let s = Suite::new();
    let slot = s.preparing();
    s.checks(10, &[("linux-rust", "FAILURE"), ("linux-web", "PENDING")]);
    let refused = s.update(
        slot,
        &["--ready", "--ci-override", "the oasdiff job is poisoned"],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("CI is still running on 1111111: linux-web (")
            && refused
                .error()
                .contains("`ci_override` covers only checks that already failed"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
    assert_eq!(count_events(&s.db(), KEY, slot, "ci-override").unwrap(), 0);

    // Every check finished: the override covers the red one.
    s.checks(10, &[("linux-rust", "FAILURE"), ("linux-web", "SUCCESS")]);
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
    s.checks(10, &[("linux-rust", "SUCCESS")]);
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
