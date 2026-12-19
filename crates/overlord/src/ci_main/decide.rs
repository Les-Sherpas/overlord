//! What main's head means. Only the head counts: an older failure is superseded by the merge after it, and the head's
//! newest run is the verdict on what main is now.

use super::github::{Commit, Run, Verdict};
use super::state::State;
use crate::secrets::store::whole_seconds;

/// What the pass does about main's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Nothing to do: no check reported yet, one still running, a restart not reported yet, or already acted on.
    Idle,
    /// Green on its first run, or green on a restart already recorded.
    Green,
    /// Red, restarted, green on the restart, not yet recorded: no ticket, noted flaky.
    Flaky(Run),
    /// Red on its first run: restart it once before calling it red (with no run id to restart, the pass treats it as
    /// [`Decision::Fail`]).
    Restart(Run),
    /// Red after the restart: a ticket.
    Fail(Run),
}

/// The decision for main's head run (`None`: no gate check reported on it yet).
pub fn decide(head: Option<&Run>, state: &State) -> Decision {
    let Some(run) = head else {
        return Decision::Idle;
    };
    let restarted = state.restarted(&run.sha);
    let acted = state.acted(&run.sha).is_some();
    // The restart's verdict: a rerun keeps the run id and posts a higher attempt, so a higher attempt is the restart's.
    // Attempts GitHub's links do not name (a job's link carries the job id, not the attempt) leave the verdict to go
    // by on the same run id, and a red one counts only once a round has seen the run pending since the restart:
    // `gh run rerun` resets the failed jobs to pending first, so a red read in the seconds before that flip is still
    // the first attempt's. A green read is unambiguous — the first attempt was red — and counts either way.
    let restarted_some = restarted.as_ref();
    let same_run = restarted_some.is_some_and(|r| {
        (run.attempt == 0 || r.attempt == 0) && run.run_id == r.run_id && run.run_id != 0
    });
    let after_restart = same_run && restarted_some.is_some_and(|r| r.pending_seen)
        || restarted_some
            .is_some_and(|r| run.attempt > 0 && r.attempt > 0 && run.attempt > r.attempt);
    match run.verdict {
        Verdict::Green if (after_restart || same_run) && !acted => Decision::Flaky(run.clone()),
        Verdict::Green => Decision::Green,
        Verdict::Red if !acted && restarted.is_none() => Decision::Restart(run.clone()),
        Verdict::Red if !acted && after_restart => Decision::Fail(run.clone()),
        // Running; red and acted on; red and its restart not reported yet.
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
    state: &State,
    now: f64,
    stale_after: i64,
) -> bool {
    head_run.is_none()
        && !state.stale_told(&head.sha)
        && head
            .committed_secs
            .is_some_and(|committed| whole_seconds(now) - committed >= stale_after)
}
