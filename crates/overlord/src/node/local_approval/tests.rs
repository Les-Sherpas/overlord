#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The node's own confirm: the helper's exits read, one dialog at a time within its caller's time, never the real
//! helper in a test process, and the text shown as the shell reads it.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::Env;

use super::{Confirmed, FakeConfirm, LocalApprover, for_node, from_exit, visible};

#[test]
fn the_helpers_exits_read_as_its_answers_and_anything_unknown_as_denied() {
    assert_eq!(from_exit(Some(0), ""), Confirmed::Approved);
    assert_eq!(from_exit(Some(1), "denied\n"), Confirmed::Denied);
    assert_eq!(from_exit(Some(1), "cancelled\n"), Confirmed::Cancelled);
    assert_eq!(from_exit(Some(2), "timed out\n"), Confirmed::TimedOut);
    assert_eq!(from_exit(Some(4), "unavailable\n"), Confirmed::Unavailable);
    assert_eq!(
        from_exit(Some(64), "unknown subcommand confirm\n"),
        Confirmed::Unavailable,
        "a helper too old for `confirm`"
    );
    for code in [Some(3), Some(5), Some(137), None] {
        assert_eq!(from_exit(code, ""), Confirmed::Denied, "{code:?}");
    }
}

#[tokio::test]
async fn a_test_process_never_draws_the_real_dialog() {
    let confirm = for_node(&Env::for_tests());
    assert_eq!(
        confirm
            .confirm("title", "rm -rf ~", Duration::from_secs(5))
            .await,
        Confirmed::Unavailable
    );
}

#[tokio::test]
async fn one_dialog_shows_at_a_time_and_the_wait_counts_against_the_callers_time() {
    let fake = FakeConfirm::slow(Confirmed::Approved, Duration::from_millis(400));
    let approver = Arc::new(LocalApprover::new(Arc::<FakeConfirm>::clone(&fake)));
    let first = {
        let approver = Arc::clone(&approver);
        tokio::spawn(async move {
            approver
                .confirm("one", "first", Duration::from_secs(5))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = approver
        .confirm("two", "second", Duration::from_millis(200))
        .await;
    assert_eq!(
        second,
        Confirmed::TimedOut,
        "it waited for the first dialog"
    );
    assert_eq!(first.await.unwrap(), Confirmed::Approved);
    let shown: Vec<String> = fake.shown().into_iter().map(|s| s.text).collect();
    assert_eq!(shown, ["first"], "the second never drew a dialog");
}

#[test]
fn what_could_hide_in_the_text_is_shown_as_its_code_point() {
    assert_eq!(
        visible("echo ok\u{202e}\u{200b}; rm\u{00a0}x\n\tdone"),
        "echo ok<U+202E><U+200B>; rm<U+00A0>x\n\tdone"
    );
}
