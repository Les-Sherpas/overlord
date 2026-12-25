//! A push needs a fresh review from the slot's owner, not a daemon job.

use super::auto_ready::{open_for_gate, self_reviewed};
use super::callable::round;
use super::*;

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
