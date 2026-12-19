//! A slot whose pull request turns conflicting after another lands gets one fixed notice telling its session to rebase,
//! its stale wait card ends, a slot waiting on another task is told once that link resolves, and a conflict left
//! unfixed 30 minutes after the notice tells the main session once.

use super::callable::round;
use super::*;
use crate::merge::rebase_needed::{CANT_HOLD, ESCALATE_AFTER_SECONDS, REBASE_NEEDED};
use crate::store::task_deps;

const CAUSE: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// `#5` open on [`HEAD_A`], green, changing `src/a.rs` and `db/migrations.rs`, GitHub saying `mergeable`; the base
/// changed `src/a.rs` since in [`CAUSE`].
fn open_pr(fx: &Fx, mergeable: &str) {
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "headRefOid": HEAD_A, "headRefName": "fix",
                "baseRefName": "main", "baseRefOid": "b".repeat(40), "mergeable": mergeable,
                "additions": 1, "deletions": 0, "changedFiles": 2,
                "files": [{"path": "src/a.rs"}, {"path": "db/migrations.rs"}],
                "statusCheckRollup": [{"name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS"}],
            })
            .to_string(),
        ),
    );
    fx.exec.on(
        &format!("compare/{HEAD_A}...main"),
        Ran::ok(
            json!({"files": ["src/a.rs", "README.md"], "commits": [[CAUSE, "feat: other (#9)"]]})
                .to_string(),
        ),
    );
    fx.exec.on("commits?sha=main&path=src/a.rs", Ran::ok(CAUSE));
}

/// A `pr-merged` wait card Ann raised on `fix`.
fn merge_card(fx: &Fx) -> i64 {
    blockers::raise(
        &fx.db(),
        KEY,
        &NewBlocker {
            slug: "fix",
            kind: BlockerKind::Wait,
            name: "pr-merged",
            target: None,
            prose: "Waits for its pull request to merge",
            detail: None,
            owner: None,
            raised_by: "Ann",
            next_ts: None,
            every_s: None,
        },
        T0,
    )
    .unwrap()
    .0
}

fn rebase_notices(fx: &Fx, to: &str) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|n| n.0 == to && head(n).contains("rebase needed"))
        .map(|n| n.1.clone())
        .collect()
}

#[tokio::test]
async fn a_merge_that_makes_a_slot_conflict_tells_its_session_once_and_ends_its_stale_wait() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    let card = merge_card(&fx);
    open_pr(&fx, "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    assert!(
        rebase_notices(&fx, "Ann").is_empty(),
        "a mergeable slot is told nothing"
    );
    assert!(
        blockers::get(&fx.db(), KEY, card)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_none()
    );

    open_pr(&fx, "CONFLICTING");
    round(&fx, T0 + 2.0).await;
    round(&fx, T0 + 3.0).await;
    let told = rebase_notices(&fx, "Ann");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("[fix] rebase needed"), "{}", told[0]);
    assert!(
        told[0].contains(&format!(
            "{MERGE_REPO}#5 conflicts with main since ccccccc (feat: other (#9)): files src/a.rs; rebase on origin/main, keep both sides"
        )),
        "{}",
        told[0]
    );
    let ended = blockers::get(&fx.db(), KEY, card).unwrap().unwrap();
    assert_eq!(ended.outcome.as_deref(), Some(CANT_HOLD));
    assert!(ended.woken_ts.is_some());
    assert!(
        blockers::open_all(&fx.db(), KEY)
            .unwrap()
            .iter()
            .all(|c| c.id != card),
        "the ended card leaves the open list the panel shows"
    );
    assert_eq!(count_events(&fx.db(), KEY, 1, REBASE_NEEDED).unwrap(), 1);
    let waiting = crate::swarm::waiting_on::waiting_on_one(&fx.db(), KEY, "fix", T0 + 3.0)
        .unwrap()
        .unwrap();
    assert_eq!(waiting.text, "Rebase needed: src/a.rs");
    let slot = merge_slot_now(&fx);
    let line = crate::merge::slots::slot_line(&fx.db(), &slot, T0 + 3.0).unwrap();
    assert!(line.contains("rebase needed: src/a.rs"), "{line}");
    assert!(
        rebase_notices(&fx, "Lead").is_empty(),
        "the main session hears nothing"
    );
}

#[tokio::test]
async fn a_slot_waiting_on_another_task_is_told_once_that_link_resolves() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    fx.sql(&format!(
        "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('{KEY}', 'first', '', {T0})"
    ));
    task_deps::declare(
        &fx.db(),
        KEY,
        "fix",
        "first",
        "the migration file lands first",
        "Ann",
        T0,
    )
    .unwrap();
    open_pr(&fx, "CONFLICTING");
    round(&fx, T0 + 1.0).await;
    assert!(
        rebase_notices(&fx, "Ann").is_empty(),
        "not while it waits on `first`"
    );
    task_deps::resolve(&fx.db(), KEY, "fix", "first", "done:first", T0 + 2.0).unwrap();
    round(&fx, T0 + 3.0).await;
    round(&fx, T0 + 4.0).await;
    assert_eq!(rebase_notices(&fx, "Ann").len(), 1);
}

#[tokio::test]
async fn a_conflict_left_unfixed_thirty_minutes_after_its_notice_tells_the_main_session_once() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    open_pr(&fx, "CONFLICTING");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + ESCALATE_AFTER_SECONDS).await;
    assert!(
        rebase_notices(&fx, "Lead").is_empty(),
        "not before 30 minutes"
    );
    round(&fx, T0 + 1.0 + ESCALATE_AFTER_SECONDS).await;
    round(&fx, T0 + 2.0 + ESCALATE_AFTER_SECONDS).await;
    assert_eq!(rebase_notices(&fx, "Lead").len(), 1);
    assert_eq!(rebase_notices(&fx, "Ann").len(), 1);
}
