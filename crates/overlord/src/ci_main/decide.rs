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

#[cfg(test)]
mod tests {
    use super::super::github::{Check, CheckState, RunRef};
    use super::super::state::{Acted, Restarted};
    use super::*;

    fn run(run_id: u64, attempt: u64, verdict: Verdict) -> Run {
        let state = match verdict {
            Verdict::Running => CheckState::Pending,
            Verdict::Green => CheckState::Success,
            Verdict::Red => CheckState::Failure,
        };
        Run {
            sha: "a".repeat(40),
            run_id,
            attempt,
            url: format!("https://github.com/o/r/actions/runs/{run_id}"),
            verdict,
            checks: vec![Check {
                name: "main / rust".to_owned(),
                state,
                run: RunRef { run_id, attempt },
                url: format!("https://github.com/o/r/actions/runs/{run_id}/attempts/{attempt}"),
            }],
        }
    }

    fn restarted_at(run_id: u64, attempt: u64) -> State {
        let mut state = State::default();
        state.set_restarted(
            &"a".repeat(40),
            Restarted {
                run_id,
                attempt,
                url: String::new(),
                failed: vec!["main / rust".to_owned()],
                pending_seen: true,
            },
        );
        state
    }

    #[test]
    fn no_check_on_the_head_or_one_still_running_waits() {
        assert_eq!(decide(None, &State::default()), Decision::Idle);
        assert_eq!(
            decide(Some(&run(9, 1, Verdict::Running)), &State::default()),
            Decision::Idle
        );
    }

    #[test]
    fn green_is_green() {
        assert_eq!(
            decide(Some(&run(9, 1, Verdict::Green)), &State::default()),
            Decision::Green
        );
    }

    #[test]
    fn a_red_head_is_restarted_once_before_it_is_called_red() {
        let red = run(9, 1, Verdict::Red);
        assert_eq!(
            decide(Some(&red), &State::default()),
            Decision::Restart(red.clone())
        );
        assert_eq!(
            decide(Some(&red), &restarted_at(9, 1)),
            Decision::Idle,
            "the restart has not reported yet"
        );
        let again = run(9, 2, Verdict::Red);
        assert_eq!(
            decide(Some(&again), &restarted_at(9, 1)),
            Decision::Fail(again)
        );
        let moved = run(10, 1, Verdict::Red);
        assert_eq!(
            decide(Some(&moved), &restarted_at(9, 1)),
            Decision::Idle,
            "a different run is a new push, not the restart's verdict"
        );
    }

    #[test]
    fn without_named_attempts_the_same_run_s_verdict_is_the_restart_s() {
        let red = run(9, 0, Verdict::Red);
        assert_eq!(
            decide(Some(&red), &restarted_at(9, 0)),
            Decision::Fail(red.clone())
        );
        let green = run(9, 0, Verdict::Green);
        assert_eq!(
            decide(Some(&green), &restarted_at(9, 0)),
            Decision::Flaky(green.clone())
        );
    }

    #[test]
    fn a_same_run_verdict_before_the_restart_s_pending_round_is_still_the_first_attempt_s() {
        let mut state = State::default();
        state.set_restarted(
            &"a".repeat(40),
            Restarted {
                run_id: 9,
                attempt: 0,
                url: String::new(),
                failed: vec!["main / rust".to_owned()],
                pending_seen: false,
            },
        );
        assert_eq!(
            decide(Some(&run(9, 0, Verdict::Red)), &state),
            Decision::Idle,
            "the red read in the seconds after `gh run rerun` is the first attempt's"
        );
        assert_eq!(
            decide(Some(&run(9, 0, Verdict::Green)), &state),
            Decision::Flaky(run(9, 0, Verdict::Green)),
            "a green read is unambiguous: the first attempt was red"
        );
        state.set_restarted_pending(&"a".repeat(40));
        assert_eq!(
            decide(Some(&run(9, 0, Verdict::Red)), &state),
            Decision::Fail(run(9, 0, Verdict::Red))
        );
    }

    #[test]
    fn green_on_the_restart_is_flaky_once() {
        let green = run(9, 2, Verdict::Green);
        let mut state = restarted_at(9, 1);
        assert_eq!(decide(Some(&green), &state), Decision::Flaky(green.clone()));
        state.set_acted(&green.sha, 9, Acted::Flaky);
        assert_eq!(decide(Some(&green), &state), Decision::Green);
    }

    #[test]
    fn a_failure_already_acted_on_is_left_alone() {
        let mut state = restarted_at(9, 1);
        state.set_acted(
            &"a".repeat(40),
            9,
            Acted::Ticket {
                slug: "ci-main-aaaaaaa".to_owned(),
            },
        );
        assert_eq!(
            decide(Some(&run(9, 2, Verdict::Red)), &state),
            Decision::Idle
        );
    }

    fn head(committed_secs: Option<i64>) -> Commit {
        Commit {
            sha: "a".repeat(40),
            subject: String::new(),
            author: String::new(),
            committed_secs,
            checks: Vec::new(),
            release_checks: Vec::new(),
        }
    }

    #[test]
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "whole numbers of seconds"
    )]
    fn a_head_with_no_check_is_stale_the_second_its_own_window_ends() {
        let state = State::default();
        let pushed = 1_000_000_i64;
        let commit = head(Some(pushed));
        let at = |offset: i64| (pushed + offset) as f64;
        let default = crate::config::stored::CI_STALE_AFTER_SECONDS;
        assert!(!head_is_stale(
            &commit,
            None,
            &state,
            at(default - 1),
            default
        ));
        assert!(head_is_stale(&commit, None, &state, at(default), default));
        // The window the workspace stored, not the default: an hour is an hour.
        assert!(!head_is_stale(&commit, None, &state, at(3599), 3600));
        assert!(head_is_stale(&commit, None, &state, at(3600), 3600));
    }

    #[test]
    fn a_head_with_any_check_is_never_stale_even_pending_for_hours() {
        let pending = run(9, 1, Verdict::Running);
        let window = crate::config::stored::CI_STALE_AFTER_SECONDS;
        assert!(!head_is_stale(
            &head(Some(0)),
            Some(&pending),
            &State::default(),
            1e9,
            window
        ));
    }

    #[test]
    fn a_head_is_stale_once_and_never_when_its_date_is_unknown() {
        let window = crate::config::stored::CI_STALE_AFTER_SECONDS;
        let mut state = State::default();
        assert!(!head_is_stale(&head(None), None, &state, 1e9, window));
        assert!(head_is_stale(&head(Some(0)), None, &state, 1e9, window));
        state.set_stale_told(&"a".repeat(40));
        assert!(!head_is_stale(&head(Some(0)), None, &state, 1e9, window));
    }
}
