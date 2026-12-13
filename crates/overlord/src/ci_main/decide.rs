//! What main's head means. Only the head counts: an older failure is superseded by the merge after it, and the head's
//! newest pipeline is the verdict on what main is now.

use super::github::{Commit, Run, Verdict};
use super::state::State;
use crate::secrets::store::whole_seconds;

/// What the pass does about main's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Nothing to do: no pipeline reported yet, one still running, a restart not reported yet, or already acted on.
    Idle,
    /// Green on its first pipeline, or green on a restart already recorded.
    Green,
    /// Red, restarted, green on the restart, not yet recorded: no ticket, noted flaky.
    Flaky(Run),
    /// Red on its first pipeline: restart it once before calling it red (with no Woodpecker token to restart it with,
    /// the pass treats it as [`Decision::Fail`]).
    Restart(Run),
    /// Red after the restart: a ticket.
    Fail(Run),
}

/// The decision for main's head run (`None`: no Woodpecker pipeline reported on it yet).
pub fn decide(head: Option<&Run>, state: &State) -> Decision {
    let Some(run) = head else {
        return Decision::Idle;
    };
    let restarted = state.restarted(&run.sha);
    let acted = state.acted(&run.sha).is_some();
    let after_restart = restarted.is_some_and(|r| run.pipeline.number > r.pipeline);
    match run.verdict {
        Verdict::Green if after_restart && !acted => Decision::Flaky(run.clone()),
        Verdict::Green => Decision::Green,
        Verdict::Red if !acted && restarted.is_none() => Decision::Restart(run.clone()),
        Verdict::Red if !acted && after_restart => Decision::Fail(run.clone()),
        // Running; red and acted on; red and its restart not reported yet.
        Verdict::Running | Verdict::Red => Decision::Idle,
    }
}

/// Whether main's head has gone `stale_after` seconds (`ci-main.stale-after-seconds`, a whole number of seconds) with
/// no Woodpecker status, and the main session was not told yet. `head_run` is what its statuses say, `now` epoch
/// seconds; the workspace's value comes from [`CiConfig`](super::pass::CiConfig). A head whose commit date is unknown
/// is never stale.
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
    use super::super::github::{Check, CheckState, PipelineRef};
    use super::super::state::{Acted, Restarted};
    use super::*;

    fn run(pipeline: u64, verdict: Verdict) -> Run {
        let state = match verdict {
            Verdict::Running => CheckState::Pending,
            Verdict::Green => CheckState::Success,
            Verdict::Red => CheckState::Failure,
        };
        let pipeline = PipelineRef {
            repo_id: 3,
            number: pipeline,
        };
        Run {
            sha: "a".repeat(40),
            pipeline,
            url: pipeline.url("https://ci.example"),
            verdict,
            checks: vec![Check {
                name: "linux-rust".to_owned(),
                state,
                pipeline,
                url: format!("{}/1", pipeline.url("https://ci.example")),
            }],
        }
    }

    fn restarted_at(pipeline: u64) -> State {
        let mut state = State::default();
        state.set_restarted(
            &"a".repeat(40),
            Restarted {
                pipeline,
                url: String::new(),
                failed: vec!["linux-rust".to_owned()],
            },
        );
        state
    }

    #[test]
    fn no_pipeline_on_the_head_or_one_still_running_waits() {
        assert_eq!(decide(None, &State::default()), Decision::Idle);
        assert_eq!(
            decide(Some(&run(9, Verdict::Running)), &State::default()),
            Decision::Idle
        );
    }

    #[test]
    fn green_is_green() {
        assert_eq!(
            decide(Some(&run(9, Verdict::Green)), &State::default()),
            Decision::Green
        );
    }

    #[test]
    fn a_red_head_is_restarted_once_before_it_is_called_red() {
        let red = run(9, Verdict::Red);
        assert_eq!(
            decide(Some(&red), &State::default()),
            Decision::Restart(red.clone())
        );
        assert_eq!(
            decide(Some(&red), &restarted_at(9)),
            Decision::Idle,
            "the restart's pipeline has not reported yet"
        );
        let again = run(10, Verdict::Red);
        assert_eq!(
            decide(Some(&again), &restarted_at(9)),
            Decision::Fail(again)
        );
    }

    #[test]
    fn green_on_the_restart_is_flaky_once() {
        let green = run(10, Verdict::Green);
        let mut state = restarted_at(9);
        assert_eq!(decide(Some(&green), &state), Decision::Flaky(green.clone()));
        state.set_acted(&green.sha, 10, Acted::Flaky);
        assert_eq!(decide(Some(&green), &state), Decision::Green);
    }

    #[test]
    fn a_failure_already_acted_on_is_left_alone() {
        let mut state = restarted_at(9);
        state.set_acted(
            &"a".repeat(40),
            10,
            Acted::Ticket {
                slug: "ci-main-aaaaaaa".to_owned(),
            },
        );
        assert_eq!(decide(Some(&run(10, Verdict::Red)), &state), Decision::Idle);
    }

    fn head(committed_secs: Option<i64>) -> Commit {
        Commit {
            sha: "a".repeat(40),
            subject: String::new(),
            author: String::new(),
            committed_secs,
            checks: Vec::new(),
            tag_checks: Vec::new(),
        }
    }

    #[test]
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "whole numbers of seconds"
    )]
    fn a_head_with_no_status_is_stale_the_second_its_own_window_ends() {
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
    fn a_head_with_any_status_is_never_stale_even_pending_for_hours() {
        let pending = run(9, Verdict::Running);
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
