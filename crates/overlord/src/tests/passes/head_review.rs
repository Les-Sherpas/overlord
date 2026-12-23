//! A push needs a fresh review from the slot's owner, not a daemon job.

use super::auto_ready::{open_for_gate, self_reviewed};
use super::callable::{added_labels, app_installed, github_takes_labels, in_label_lane, round};
use super::*;
use crate::daemon::restart::retire_daemon_reviews;

#[tokio::test]
async fn a_pushed_head_waits_for_an_exact_head_owner_verdict_without_dispatching_a_review() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    self_reviewed(&fx, HEAD_A, 0, T0);
    open_for_gate(&fx, HEAD_B, "SUCCESS", "MERGEABLE");

    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 600.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert_eq!(merge_slot_now(&fx).head_sha, HEAD_B);
    assert_eq!(
        fx.db()
            .conn()
            .query_row::<(i64, i64, i64), _, _>(
                "SELECT (SELECT COUNT(*) FROM jobs WHERE type='merge.review'),
                        (SELECT COUNT(*) FROM jobs_dead WHERE type='merge.review'),
                        (SELECT COUNT(*) FROM merge_head_reviews)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            )
            .unwrap(),
        (0, 0, 0),
        "a new head schedules no review, even long after the previous debounce"
    );
    assert!(
        fx.told
            .sent()
            .iter()
            .any(|n| n.0 == "Orch" && body(n).contains("owner must review the new head")),
        "the orchestrator knows who must act"
    );

    self_reviewed(&fx, HEAD_B, 0, T0 + 601.0);
    round(&fx, T0 + 602.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn a_legacy_queue_label_comes_off_when_startup_demotes_its_slot_on_the_same_head() {
    let mut fx = Fx::new();
    let _app = app_installed(&mut fx);
    merge_slot(&fx, "ready");
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    in_label_lane(&fx);
    github_takes_labels(&fx);
    crate::merge::slots::event(
        &fx.db(),
        KEY,
        1,
        T0,
        crate::merge::ecluse::LABELLED,
        &format!("{HEAD_A} queue"),
    )
    .unwrap();

    retire_daemon_reviews(&fx.db(), T0 + 1.0).unwrap();
    round(&fx, T0 + 2.0).await;
    round(&fx, T0 + 3.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    assert_eq!(slot.head_sha, HEAD_A);
    assert_eq!(added_labels(&fx), Vec::<String>::new());
    let removed = fx.exec.calls("-X DELETE");
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert!(removed[0].contains("/issues/5/labels/queue"), "{removed:?}");
}
