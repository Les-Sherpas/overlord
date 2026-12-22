//! overlordd reviews every head of an attached slot itself (`merge::head_review`): the slots pass schedules it, the
//! `merge.review` job runs the reviewer on the exact head and records its verdict as `overlord`, and auto-ready then
//! readies a clean, green head whatever its session does. Run through the real job queue, a fake reviewer answering.

use std::collections::VecDeque;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use tokio::sync::oneshot;

use super::auto_ready::{auto_readies, open_for_gate, self_reviewed};
use super::callable::round;
use super::*;
use crate::jobs::queue::{ClaimFilter, WorkOpts, release_claims, work_once};
use crate::jobs::{JobDeps, JobTables};
use crate::merge::head_review::job::{
    Finding, HeadReviewer, ReviewAsk, Verdict, head_review_handlers,
};
use crate::merge::head_review::{DEBOUNCE_SECONDS, ReviewState, review_event, review_of_head};
use crate::merge::slots::self_review_on;
use crate::rpc::fake::FakeHost;

/// What runs as the fake reviewer reviews: a push meanwhile.
type Meanwhile = Box<dyn Fn(&Swarm) + Send + Sync>;

/// What the fake reviewer answers, in order, and the heads it was asked; `then` runs as it reviews.
#[derive(Default)]
struct Reviewer {
    answers: Mutex<VecDeque<Result<Verdict, String>>>,
    asked: Mutex<Vec<String>>,
    then: Mutex<Option<Meanwhile>>,
    gate: Mutex<Option<oneshot::Receiver<()>>>,
}

impl std::fmt::Debug for Reviewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reviewer").finish_non_exhaustive()
    }
}

impl Reviewer {
    fn answering(answers: Vec<Result<Verdict, String>>) -> Arc<Reviewer> {
        Arc::new(Reviewer {
            answers: Mutex::new(answers.into()),
            ..Reviewer::default()
        })
    }

    fn staged(answer: Result<Verdict, String>) -> (Arc<Reviewer>, oneshot::Sender<()>) {
        let reviewer = Self::answering(vec![answer]);
        let (resume, gate) = oneshot::channel();
        *reviewer.gate.lock().unwrap() = Some(gate);
        (reviewer, resume)
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl HeadReviewer for Reviewer {
    fn review<'a>(&'a self, s: &'a Swarm, ask: &'a ReviewAsk) -> BoxFuture<'a, Verdict> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(ask.sha.clone());
            if let Some(then) = self.then.lock().unwrap().as_ref() {
                then(s);
            }
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                gate.await.unwrap();
            }
            match self.answers.lock().unwrap().pop_front() {
                Some(Ok(v)) => Ok(v),
                Some(Err(why)) => Err(Error::internal(why)),
                None => Err(Error::internal("no answer scripted")),
            }
        })
    }
}

fn clean() -> Verdict {
    Verdict {
        overall_correctness: "correct".to_owned(),
        explanation: "no bug found".to_owned(),
        findings: Vec::new(),
    }
}

fn with_findings() -> Verdict {
    Verdict {
        overall_correctness: "incorrect".to_owned(),
        explanation: "one bug".to_owned(),
        findings: vec![
            Finding {
                title: "Guard the empty list".to_owned(),
                body: "first() indexes an empty slice".to_owned(),
                priority: 1,
                file_path: Some("src/a.rs".to_owned()),
                line_start: Some(3),
            },
            Finding {
                title: "Name the constant".to_owned(),
                body: "a nit".to_owned(),
                priority: 3,
                file_path: None,
                line_start: None,
            },
        ],
    }
}

/// One pass of a `merge.review` consumer over the queue, `idle` its claim idle time.
async fn work(fx: &Fx, reviewer: &Arc<Reviewer>, idle: Duration) {
    let swarm = fx.swarm.clone();
    let open: crate::daemon::boot::OpenSwarm = Arc::new(move || Ok(swarm.clone()));
    let as_reviewer: Arc<dyn HeadReviewer> = Arc::<Reviewer>::clone(reviewer);
    let tables = JobTables::unchecked(head_review_handlers(open, as_reviewer));
    let deps = JobDeps {
        db: Arc::clone(&fx.swarm.db),
        notify: Arc::<Told>::clone(&fx.told),
        env: fx.world.env.clone(),
        clock: Arc::new(fx.clock.clone()),
        rpc: Arc::new(FakeHost::down()),
    };
    let opts = WorkOpts {
        block: None,
        claim_idle: idle,
        filter: ClaimFilter {
            only: Some(vec!["merge.review".to_owned()]),
            batch: Some(1),
            ..ClaimFilter::default()
        },
    };
    work_once(&deps, &tables, "host-9", &opts, &|| false)
        .await
        .unwrap();
}

fn review_state(fx: &Fx, sha: &str) -> Option<ReviewState> {
    review_of_head(&fx.db(), KEY, MERGE_REPO, 5, sha)
        .unwrap()
        .map(|r| r.state)
}

/// The notices `who` was sent whose body starts with `prefix`.
fn told(fx: &Fx, who: &str, prefix: &str) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|n| n.0 == who && body(n).starts_with(prefix))
        .map(|n| body(n).to_owned())
        .collect()
}

/// Slot #1 preparing on `HEAD_A`, green, its holder Ann, an orchestrator; the first round sees the head and the one
/// after the debounce queues its review.
async fn queued(fx: &Fx) {
    merge_slot(fx, "preparing");
    orchestrator(fx);
    open_for_gate(fx, HEAD_A, "SUCCESS", "MERGEABLE");
    round(fx, T0 + 1.0).await;
    assert_eq!(review_state(fx, HEAD_A), Some(ReviewState::Waiting));
    round(fx, T0 + 1.0 + DEBOUNCE_SECONDS).await;
    assert_eq!(review_state(fx, HEAD_A), Some(ReviewState::Queued));
}

#[tokio::test]
async fn a_pushed_head_whose_session_never_acts_is_reviewed_and_marked_ready() {
    let fx = Fx::new();
    queued(&fx).await;
    // The holder is dead, as #1122's was: no notice reaches it.
    fx.told.refuse(Some("rpc Ann is not running"));
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(reviewer.asked(), [HEAD_A]);
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Done));
    let slot = merge_slot_now(&fx);
    let recorded = self_review_on(&fx.db(), KEY, &slot).unwrap().unwrap();
    assert_eq!(
        (recorded.session.as_str(), recorded.findings),
        ("overlord", 0)
    );
    round(&fx, T0 + 200.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(auto_readies(&fx), 1);
}

#[tokio::test]
async fn a_red_head_is_reviewed_too() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    open_for_gate(&fx, HEAD_A, "FAILURE", "MERGEABLE");
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 1.0 + DEBOUNCE_SECONDS).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Queued));
}

#[tokio::test]
async fn a_head_written_by_a_path_with_no_hook_is_still_reviewed_the_next_round() {
    let fx = Fx::new();
    queued(&fx).await;
    fx.sql(&format!(
        "UPDATE merge_slot SET head_sha='{HEAD_B}' WHERE slot_no=1"
    ));
    open_for_gate(&fx, HEAD_B, "SUCCESS", "MERGEABLE");
    round(&fx, T0 + 200.0).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Superseded));
    assert_eq!(review_state(&fx, HEAD_B), Some(ReviewState::Waiting));
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(
        reviewer.asked(),
        Vec::<String>::new(),
        "the superseded head's job runs nothing"
    );
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// Move off A long enough to supersede its first job, then queue a new review of A.
async fn requeue_head_a(fx: &Fx) {
    for (head, at) in [(HEAD_B, T0 + 200.0), (HEAD_A, T0 + 201.0)] {
        fx.db()
            .conn()
            .execute("UPDATE merge_slot SET head_sha=?1 WHERE slot_no=1", [head])
            .unwrap();
        open_for_gate(fx, head, "SUCCESS", "MERGEABLE");
        round(fx, at).await;
    }
    assert_eq!(review_state(fx, HEAD_A), Some(ReviewState::Waiting));
    round(fx, T0 + 201.0 + DEBOUNCE_SECONDS).await;
    assert_eq!(review_state(fx, HEAD_A), Some(ReviewState::Queued));
}

#[tokio::test]
async fn an_old_queued_job_does_not_review_a_head_queued_again() {
    let fx = Fx::new();
    queued(&fx).await;
    requeue_head_a(&fx).await;
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert!(reviewer.asked().is_empty(), "the old job did not run");
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Queued));
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(reviewer.asked(), [HEAD_A]);
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Done));
    assert_eq!(
        count_events(&fx.db(), KEY, 1, review_event::QUEUED).unwrap(),
        2
    );
}

#[tokio::test]
async fn an_old_running_jobs_verdict_or_error_does_not_change_its_replacement() {
    for answer in [Ok(with_findings()), Err("old reviewer failed".to_owned())] {
        let fx = Fx::new();
        queued(&fx).await;
        let (old, resume_old) = Reviewer::staged(answer);
        let mut old_work = pin!(work(&fx, &old, Duration::from_secs(600)));
        assert!(poll_once(old_work.as_mut()).is_pending());
        assert_eq!(old.asked(), [HEAD_A]);

        requeue_head_a(&fx).await;
        let (new, resume_new) = Reviewer::staged(Ok(clean()));
        let mut new_work = pin!(work(&fx, &new, Duration::from_secs(600)));
        assert!(poll_once(new_work.as_mut()).is_pending());
        assert_eq!(new.asked(), [HEAD_A]);

        resume_old.send(()).unwrap();
        old_work.await;
        assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Running));
        let slot = merge_slot_now(&fx);
        assert!(self_review_on(&fx.db(), KEY, &slot).unwrap().is_none());

        resume_new.send(()).unwrap();
        new_work.await;
        assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Done));
        let recorded = self_review_on(&fx.db(), KEY, &slot).unwrap().unwrap();
        assert_eq!(recorded.findings, 0);
        assert_eq!(
            told(&fx, "Ann", "overlord reviewed slot #1"),
            Vec::<String>::new()
        );
    }
}

#[tokio::test]
async fn an_old_running_jobs_watch_cancels_it_even_with_a_replacement_running() {
    let fx = Fx::new();
    queued(&fx).await;
    let (old, resume_old) = Reviewer::staged(Ok(with_findings()));
    let mut old_work = pin!(work(&fx, &old, Duration::from_secs(600)));
    assert!(poll_once(old_work.as_mut()).is_pending());
    assert_eq!(old.asked(), [HEAD_A]);

    requeue_head_a(&fx).await;
    let (new, resume_new) = Reviewer::staged(Ok(clean()));
    let mut new_work = pin!(work(&fx, &new, Duration::from_secs(600)));
    assert!(poll_once(new_work.as_mut()).is_pending());
    assert_eq!(new.asked(), [HEAD_A]);

    assert!(
        poll_once(old_work.as_mut()).is_ready(),
        "the old review was cancelled"
    );
    assert!(resume_old.send(()).is_err());
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Running));
    resume_new.send(()).unwrap();
    new_work.await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Done));
}

#[tokio::test]
async fn a_review_whose_head_moved_while_it_ran_records_nothing() {
    let fx = Fx::new();
    queued(&fx).await;
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    *reviewer.then.lock().unwrap() = Some(Box::new(|s: &Swarm| {
        s.db()
            .conn()
            .execute_batch(&format!(
                "UPDATE merge_slot SET head_sha='{HEAD_B}' WHERE slot_no=1"
            ))
            .unwrap();
    }));
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Superseded));
    let none = fx
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM merge_self_reviews", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    assert_eq!(none, 0);
}

#[tokio::test]
async fn a_review_recorded_by_hand_while_overlords_ran_stands() {
    let fx = Fx::new();
    queued(&fx).await;
    let reviewer = Reviewer::answering(vec![Ok(with_findings())]);
    *reviewer.then.lock().unwrap() = Some(Box::new(|s: &Swarm| {
        let slot = crate::merge::slots::slot_of_no(&s.db(), KEY, 1)
            .unwrap()
            .unwrap();
        crate::merge::slots::record_self_review(
            &s.db(),
            KEY,
            &slot,
            &crate::merge::slots::NewSelfReview {
                sha: HEAD_A,
                tool: crate::merge::slots::ReviewTool::OmpReview,
                findings: 0,
                summary: "reviewed by hand",
                session: "Ann",
            },
            T0 + 100.0,
        )
        .unwrap();
    }));
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Covered));
    let slot = merge_slot_now(&fx);
    let stands = self_review_on(&fx.db(), KEY, &slot).unwrap().unwrap();
    assert_eq!((stands.session.as_str(), stands.findings), ("Ann", 0));
    assert_eq!(told(&fx, "Ann", "overlord reviewed slot #1").len(), 0);
}

#[tokio::test]
async fn a_review_with_findings_tells_the_holder_and_keeps_the_slot_preparing() {
    let fx = Fx::new();
    queued(&fx).await;
    let reviewer = Reviewer::answering(vec![Ok(with_findings())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    let slot = merge_slot_now(&fx);
    let recorded = self_review_on(&fx.db(), KEY, &slot).unwrap().unwrap();
    assert_eq!(recorded.findings, 1, "the P3 nit never blocks");
    let notices = told(&fx, "Ann", "overlord reviewed slot #1");
    assert_eq!(notices.len(), 1, "{:?}", fx.told.sent());
    assert!(
        notices[0].contains("Guard the empty list"),
        "{}",
        notices[0]
    );
    assert!(notices[0].contains("`merge_review`"), "{}", notices[0]);
    round(&fx, T0 + 200.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    assert_eq!(auto_readies(&fx), 0);
}

#[tokio::test]
async fn findings_go_to_the_orchestrator_when_the_holder_cannot_be_told() {
    let fx = Fx::new();
    queued(&fx).await;
    fx.sql(&format!(
        "UPDATE sessions SET retired_ts={T0} WHERE name='Ann'"
    ));
    let reviewer = Reviewer::answering(vec![Ok(with_findings())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    let notices = told(&fx, "Orch", "overlord reviewed slot #1");
    assert_eq!(notices.len(), 1, "{:?}", fx.told.sent());
}

#[tokio::test]
async fn a_dismissal_recorded_after_the_review_lets_the_slot_ready() {
    let fx = Fx::new();
    queued(&fx).await;
    let reviewer = Reviewer::answering(vec![Ok(with_findings())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    self_reviewed(&fx, HEAD_A, 0, T0 + 150.0);
    round(&fx, T0 + 200.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn a_hand_recorded_review_cancels_the_queued_one() {
    let fx = Fx::new();
    queued(&fx).await;
    self_reviewed(&fx, HEAD_A, 0, T0 + 120.0);
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(reviewer.asked(), Vec::<String>::new());
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Covered));
}

#[tokio::test]
async fn a_review_that_keeps_failing_ends_failed_and_tells_once() {
    let fx = Fx::new();
    queued(&fx).await;
    let reviewer = Reviewer::answering(
        (0..=crate::jobs::queue::MAX_DELIVERIES)
            .map(|_| Err("Mimic unreachable".to_owned()))
            .collect(),
    );
    for _ in 0..=crate::jobs::queue::MAX_DELIVERIES {
        work(&fx, &reviewer, Duration::ZERO).await;
    }
    let dead = fx
        .db()
        .conn()
        .query_row("SELECT COUNT(*) FROM jobs_dead", [], |r| r.get::<_, i64>(0))
        .unwrap();
    assert_eq!(dead, 1, "buried after its deliveries");
    round(&fx, T0 + 300.0).await;
    round(&fx, T0 + 400.0).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Failed));
    let holder = told(&fx, "Ann", "overlord did not review slot #1");
    let orch = told(&fx, "Orch", "overlord did not review slot #1");
    assert_eq!((holder.len(), orch.len()), (1, 1), "{:?}", fx.told.sent());
    assert!(holder[0].contains("Mimic unreachable"), "{}", holder[0]);
}

#[tokio::test]
async fn a_running_review_survives_a_restart() {
    let fx = Fx::new();
    queued(&fx).await;
    // The overlordd that claimed it died mid-run: its row says running, its job is claimed by its consumer.
    fx.sql(&format!(
        "UPDATE merge_head_reviews SET state='running', started_ts={T0};
         UPDATE jobs SET claimed_by='host-9', claimed_ts={T0}, deliveries=1"
    ));
    release_claims(&fx.db(), "host").unwrap();
    let reviewer = Reviewer::answering(vec![Ok(clean())]);
    work(&fx, &reviewer, Duration::from_secs(600)).await;
    assert_eq!(reviewer.asked(), [HEAD_A]);
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Done));
}

#[tokio::test]
async fn a_huge_diff_is_skipped_and_named_in_the_refusal() {
    let fx = Fx::new();
    merge_slot(&fx, "preparing");
    orchestrator(&fx);
    open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
    fx.sql(&format!(
        "INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, ts)
         VALUES ('{KEY}', lower('{MERGE_REPO}'), 5, '{HEAD_A}', 'p', '[\"a\"]', 20000, {T0})"
    ));
    round(&fx, T0 + 1.0).await;
    round(&fx, T0 + 1.0 + DEBOUNCE_SECONDS).await;
    round(&fx, T0 + 200.0).await;
    assert_eq!(review_state(&fx, HEAD_A), Some(ReviewState::Skipped));
    let holder = told(&fx, "Ann", "overlord did not review slot #1");
    assert_eq!(holder.len(), 1, "{:?}", fx.told.sent());
    assert!(holder[0].contains("20000 lines"), "{}", holder[0]);
    let slot = merge_slot_now(&fx);
    let refusal = crate::merge::slots::self_review_refusal(&fx.db(), KEY, &slot, T0 + 200.0)
        .unwrap()
        .unwrap();
    assert!(
        refusal.message().contains("20000 changed lines"),
        "{}",
        refusal.message()
    );
}

#[tokio::test]
async fn ready_and_called_slots_on_an_adopted_head_are_not_reviewed() {
    for state in ["ready", "called"] {
        let fx = Fx::new();
        merge_slot(&fx, state);
        open_for_gate(&fx, HEAD_A, "SUCCESS", "MERGEABLE");
        round(&fx, T0 + 1.0).await;
        assert_eq!(review_state(&fx, HEAD_A), None, "{state}");
    }
}
