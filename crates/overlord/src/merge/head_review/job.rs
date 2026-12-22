//! The `merge.review` job: one head's review ([`super`]), run by a consumer of its own. It re-reads its row and its
//! slot first (a head that moved since is `superseded`, a head a self-review was recorded on since is `covered`),
//! marks it `running`, and asks a [`HeadReviewer`] (omp's reviewer in the daemon, [`super::omp_reviewer`]) for its
//! verdict while watching that the row still belongs to this queue job. A superseded job drops its run, killing its
//! omp. A verdict is recorded in one transaction that rechecks job ownership and the slot's head:
//! [`record_self_review`] as session `overlord`, its `findings` the findings of priority [`BLOCKING_PRIORITY`] or more
//! urgent, then the row `done`. Findings are sent to the slot's holder, to the orchestrator when the holder cannot be
//! told. A failed run puts the row back `queued` with its error and fails the job: the queue runs it again after its
//! idle time and buries it after its deliveries, which the slots pass turns into `failed`.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{OVERLORD_REVIEWER, REVIEW_ACTION, ReviewState, review_by_id, reviewable, set_state};
use crate::daemon::boot::OpenSwarm;
use crate::jobs::{JobHandler, JobPayload, handler, payload_key};
use crate::merge::slots::{
    NewSelfReview, ReviewTool, Slot, record_self_review, self_review_on, slot_of_no,
    tell_orchestrator, tell_worker,
};
use crate::rpc::backend::BoxFuture;
use crate::sha::short;
use crate::swarm::Swarm;

/// The least urgent priority that blocks the slot: P0 to P2 (`0` blocks a release, `1` fix next cycle, `2` fix
/// eventually) count as open findings; P3 (nice to have) is reported, never blocking.
pub const BLOCKING_PRIORITY: i64 = 2;
/// How often a running review looks whether its row was superseded.
const WATCH: Duration = Duration::from_secs(15);

/// What a review runs on: one head of a pull request, against its base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewAsk {
    pub key: String,
    pub repo: String,
    pub pr: i64,
    pub base: String,
    pub sha: String,
}

/// One finding of the reviewer (omp's reviewer's own output fields).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub title: String,
    pub body: String,
    /// 0 (blocks a release) to 3 (nice to have).
    pub priority: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_start: Option<i64>,
}

/// The reviewer's verdict on one head.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// `correct` or `incorrect`.
    pub overall_correctness: String,
    /// One to three sentences.
    pub explanation: String,
    #[serde(default)]
    pub findings: Vec<Finding>,
}

impl Verdict {
    /// The findings that block the slot: priority [`BLOCKING_PRIORITY`] or more urgent.
    pub fn blocking(&self) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| f.priority <= BLOCKING_PRIORITY)
            .collect()
    }
}

/// Who reviews a head: omp's reviewer in the daemon, a fake in tests.
pub trait HeadReviewer: Send + Sync + std::fmt::Debug {
    fn review<'a>(&'a self, s: &'a Swarm, ask: &'a ReviewAsk) -> BoxFuture<'a, Verdict>;
}

/// The job table of head reviews: `merge.review` on a swarm `open_swarm` opens for each run.
pub fn head_review_handlers(
    open_swarm: OpenSwarm,
    reviewer: Arc<dyn HeadReviewer>,
) -> Vec<(&'static str, JobHandler)> {
    vec![(
        REVIEW_ACTION,
        handler(move |payload, _deps| {
            let open_swarm = Arc::clone(&open_swarm);
            let reviewer = Arc::clone(&reviewer);
            async move {
                let swarm = open_swarm()?;
                run_review(&swarm, reviewer.as_ref(), &payload).await
            }
        }),
    )]
}

/// What the run's start found.
enum Start {
    /// Nothing to review any more: the row's outcome.
    Over(&'static str),
    Run(Box<(Slot, ReviewAsk)>),
}

/// A durable queue job and the head-review row it was enqueued for. Retries keep the same queue ID.
#[derive(Clone, Copy)]
struct ReviewJob<'a> {
    key: &'a str,
    review_id: i64,
    job_id: i64,
}

/// One `merge.review` job: persisted payload `{key, review}`, plus the queue's injected `job` ID.
pub async fn run_review(
    s: &Swarm,
    reviewer: &dyn HeadReviewer,
    payload: &JobPayload,
) -> Result<Value, Error> {
    let key = payload_key(payload);
    let Some(review_id) = payload.get("review").and_then(Value::as_i64) else {
        return Err(Error::internal("merge.review payload has no `review` id"));
    };
    let Some(job_id) = payload
        .get("job")
        .and_then(Value::as_str)
        .and_then(|id| id.parse().ok())
    else {
        return Err(Error::internal(
            "merge.review delivery has no valid `job` id",
        ));
    };
    let job = ReviewJob {
        key: &key,
        review_id,
        job_id,
    };
    let (slot, ask) = match start(s, job)? {
        Start::Over(outcome) => return Ok(json!({"review": review_id, "outcome": outcome})),
        Start::Run(run) => *run,
    };
    let dropped = || json!({"review": review_id, "outcome": "superseded"});
    let ran = tokio::select! {
        biased;
        verdict = reviewer.review(s, &ask) => verdict,
        result = superseded(s, job) => {
            result?;
            return Ok(dropped());
        }
    };
    let verdict = match ran {
        Err(e) => {
            let moved = s.db().conn().execute(
                "UPDATE merge_head_reviews SET state='queued', error=?3
                  WHERE id=?1 AND job_id=?2 AND state='running'",
                rusqlite::params![review_id, job_id, e.message()],
            )?;
            return if moved == 0 { Ok(dropped()) } else { Err(e) };
        }
        Ok(verdict) => verdict,
    };
    let Some(recorded) = finish(s, job, &slot, &verdict)? else {
        return Ok(dropped());
    };
    let findings = verdict.blocking();
    if !findings.is_empty() {
        tell_findings(s, &recorded, &verdict).await;
    }
    Ok(json!({"review": review_id, "outcome": "done", "findings": findings.len()}))
}

/// Start only the row's current job. A retry may pick up a `running` row after a crash.
fn start(s: &Swarm, job: ReviewJob<'_>) -> Result<Start, Error> {
    let ReviewJob {
        key,
        review_id: id,
        job_id,
    } = job;
    let db = s.db();
    let now = s.now();
    db.atomically(|| -> Result<Start, Error> {
        let Some(row) = review_by_id(&db, key, id)? else {
            return Ok(Start::Over("gone"));
        };
        if row.job_id != Some(job_id) {
            return Ok(Start::Over("superseded"));
        }
        if !matches!(row.state, ReviewState::Queued | ReviewState::Running) {
            return Ok(Start::Over(row.state.as_str()));
        }
        let slot = slot_of_no(&db, key, row.slot_no)?;
        let Some(slot) = slot.filter(|t| t.head_sha == row.sha && t.pr == Some(row.pr)) else {
            set_state(&db, id, &[row.state], ReviewState::Superseded, None, now)?;
            return Ok(Start::Over("superseded"));
        };
        if !reviewable(&db, key, &slot)? {
            set_state(&db, id, &[row.state], ReviewState::Superseded, None, now)?;
            return Ok(Start::Over("superseded"));
        }
        if self_review_on(&db, key, &slot)?.is_some() {
            set_state(&db, id, &[row.state], ReviewState::Covered, None, now)?;
            return Ok(Start::Over("covered"));
        }
        db.conn().execute(
            "UPDATE merge_head_reviews SET state='running', started_ts=?2 WHERE id=?1",
            rusqlite::params![id, now],
        )?;
        let ask = ReviewAsk {
            key: key.to_owned(),
            repo: slot.repo.clone(),
            pr: row.pr,
            base: slot.base.clone(),
            sha: row.sha.clone(),
        };
        Ok(Start::Run(Box::new((slot, ask))))
    })
}

/// Resolves once this job no longer owns a running review.
async fn superseded(s: &Swarm, job: ReviewJob<'_>) -> Result<(), Error> {
    loop {
        s.clock.sleep(WATCH).await;
        let running = s.db().conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM merge_head_reviews
                            WHERE id=?1 AND job_id=?2 AND state='running')",
            rusqlite::params![job.review_id, job.job_id],
            |r| r.get::<_, bool>(0),
        )?;
        if !running {
            return Ok(());
        }
    }
}

/// Record `verdict` on the slot's head, in one transaction that re-reads the row and the slot; the slot as recorded
/// on, or `None` when the row was superseded or the slot left the head meanwhile.
fn finish(
    s: &Swarm,
    job: ReviewJob<'_>,
    started: &Slot,
    verdict: &Verdict,
) -> Result<Option<Slot>, Error> {
    let ReviewJob {
        key,
        review_id: id,
        job_id,
    } = job;
    let db = s.db();
    let now = s.now();
    db.atomically(|| -> Result<Option<Slot>, Error> {
        let Some(row) = review_by_id(&db, key, id)? else {
            return Ok(None);
        };
        if row.job_id != Some(job_id) || row.state != ReviewState::Running {
            return Ok(None);
        }
        let slot = slot_of_no(&db, key, started.slot_no)?
            .filter(|t| t.head_sha == row.sha && t.pr == Some(row.pr));
        let reviewable_now = match &slot {
            Some(t) => reviewable(&db, key, t)?,
            None => false,
        };
        let Some(slot) = slot.filter(|_| reviewable_now) else {
            set_state(
                &db,
                id,
                &[ReviewState::Running],
                ReviewState::Superseded,
                None,
                now,
            )?;
            return Ok(None);
        };
        // A review recorded on the head while this one ran (none was there when it started) is the holder's word on
        // it, a dismissal included: it stands.
        if self_review_on(&db, key, &slot)?.is_some() {
            set_state(
                &db,
                id,
                &[ReviewState::Running],
                ReviewState::Covered,
                None,
                now,
            )?;
            return Ok(None);
        }
        let blocking = i64::try_from(verdict.blocking().len()).map_err(Error::internal)?;
        let report = serde_json::to_string(verdict).map_err(Error::internal)?;
        record_self_review(
            &db,
            key,
            &slot,
            &NewSelfReview {
                sha: &row.sha,
                tool: ReviewTool::OmpReview,
                findings: blocking,
                summary: &summary(verdict),
                session: OVERLORD_REVIEWER,
            },
            now,
        )?;
        db.conn().execute(
            "UPDATE merge_head_reviews SET state='done', findings=?2, report=?3, error=NULL, ended_ts=?4
              WHERE id=?1",
            rusqlite::params![id, blocking, report, now],
        )?;
        Ok(Some(slot))
    })
}

/// The recorded summary: the verdict's explanation, then each finding as `- [P1] title (file:line)`.
pub fn summary(verdict: &Verdict) -> String {
    let mut text = format!(
        "overlord's review (omp's reviewer): {}",
        verdict.explanation.trim()
    );
    for f in &verdict.findings {
        text.push_str("\n- ");
        text.push_str(&finding_line(f));
    }
    text
}

fn finding_line(f: &Finding) -> String {
    let at = match (&f.file_path, f.line_start) {
        (Some(file), Some(line)) => format!(" ({file}:{line})"),
        (Some(file), None) => format!(" ({file})"),
        _ => String::new(),
    };
    let blocks = if f.priority <= BLOCKING_PRIORITY {
        ""
    } else {
        ", not blocking"
    };
    format!("[P{}{blocks}] {}{at}", f.priority, f.title.trim())
}

/// The holder's notice of a review that left findings open: each finding with its body, and what to do.
pub fn findings_body(slot: &Slot, verdict: &Verdict) -> String {
    let blocking = verdict.blocking();
    let plural = if blocking.len() == 1 { "" } else { "s" };
    let mut body = format!(
        "overlord reviewed slot {}'s head {} (omp's reviewer): {} finding{plural} to fix before it can be ready.",
        slot.label(),
        short(&slot.head_sha),
        blocking.len()
    );
    for f in &verdict.findings {
        body.push_str("\n- ");
        body.push_str(&finding_line(f));
        body.push_str(": ");
        body.push_str(f.body.trim());
    }
    body.push_str(
        "\nFix them and push: overlord reviews the new head itself. A finding that is wrong: dismiss it with \
         `merge_review` on this head (`findings` the ones still open, a `summary` saying why each was dismissed).",
    );
    body
}

/// Tell `slot`'s holder the findings, the orchestrator when the holder cannot be told; logged when nobody was.
async fn tell_findings(s: &Swarm, slot: &Slot, verdict: &Verdict) {
    let body = findings_body(slot, verdict);
    match tell_worker(&s.db, s.notify.as_ref(), slot, None, &body).await {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => tracing::info!(
            "overlordd: head review {}: {}: holder not told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        ),
    }
    let to_orchestrator = format!(
        "{body}\nIts session `{}` cannot be told: fix or dismiss them, or hand the ticket on.",
        slot.session
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &to_orchestrator).await
    {
        tracing::warn!(
            "overlordd: head review {}: {}: findings: nobody told: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
}
