//! Decide what evidence or action the current head needs.

use super::github::{Commit, Run, Verdict};
use super::state::{Rerun, Restarted, State};
use crate::secrets::store::whole_seconds;

pub(super) enum Decision<'a> {
    Idle,
    Green,
    Restart,
    Reconcile(&'a Restarted),
}

/// A rollup proposes an initial action. It cannot settle an existing rerun.
pub(super) fn decide<'a>(head: &Run, state: &'a State<'_>) -> Decision<'a> {
    let acted = state.acted(&head.sha).is_some();
    let rerun = state.rerun(&head.sha);
    if !acted && let Rerun::Tracked(restarted) = rerun {
        return Decision::Reconcile(restarted);
    }
    match head.verdict {
        Verdict::Green => Decision::Green,
        Verdict::Red if !acted && matches!(rerun, Rerun::Unused) => Decision::Restart,
        Verdict::Running | Verdict::Red => Decision::Idle,
    }
}

/// Whether main's head has gone `stale_after` seconds (`ci-main.stale-after-seconds`, a whole number of seconds) with
/// no check at all, and the main session was not told yet. `head_run` is what its checks say, `now` epoch seconds;
/// the workspace's value comes from [`CiConfig`](super::pass::CiConfig). A head whose commit date is unknown is never
/// stale: a run takes minutes to finish and its check runs exist as soon as it starts, so a head with none after the
/// window has no run — the push event was lost or Actions is off.
pub fn head_is_stale(
    head: &Commit,
    head_run: Option<&Run>,
    state: &State<'_>,
    now: f64,
    stale_after: i64,
) -> bool {
    head_run.is_none()
        && !state.stale_told(&head.sha)
        && matches!(state.rerun(&head.sha), Rerun::Unused)
        && head
            .committed_secs
            .is_some_and(|committed| whole_seconds(now) - committed >= stale_after)
}
