//! The écluse lane: a repository named in `merge.ecluse-repos` lands through écluse, the merge queue
//! (`crates/ecluse`), never through a call. Everything up to `ready` is unchanged (order, attach, review, checks).
//! Then:
//!
//! - **enqueue**: the round a slot is callable (ready, approved or low-risk, green; [`super::callable`]) overlordd puts
//!   its pull request in écluse's queue (`POST /v1/entries`, pinned to the head) instead of telling the orchestrator to
//!   call it, once per head ([`QUEUED`]). The mass-deletion gate and the ready gate (`super::ready_gate`) run first: a
//!   head that fails the ready gate (no check, a required check missing, a red one, a conflict) goes back to
//!   `preparing` ([`NOT_READY`]), one whose checks still run waits a round. The squash title and body are the
//!   Conventional Commit message the land would have written;
//! - **no call**: `merge_call` refuses a slot of the lane, and the land does nothing for one (a call made before the
//!   repository joined the lane waits for its call to end): only écluse merges there, so the two never both merge;
//! - **landed**: écluse squash-merges it; the slot settles `merged` from GitHub as any merged pull request does;
//! - **ejected**: écluse's check run `écluse` on the head turns red (`checks_failed`, `conflict`, `timeout`,
//!   `not_mergeable`), so the slot settles `ci-red` and its session is told the check and its summary, as for any red
//!   check; it fixes, pushes, readies again, and the new head is queued again.
//!
//! écluse's API answers at `merge.ecluse-url` (`https://ecluse.sherpas.com` on the shared GKE cluster), with the bearer
//! token in the state dir's `ecluse-token` (0600): the value Secret Manager holds as `gke-apps-ecluse-api-token`.
//!
//! [`queues`] reads écluse's queues back (`GET /v1/queues`) for plugins (`ecluse.queues`, `api::routes::plugin_v1`): the
//! browser never talks to écluse, which sits behind an IP allowlist and this token.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::conventional::{MergedPr, required_for, squash_message};
use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::attach::not_conventional;
use super::ci::slot_ci;
use super::facts::list;
use super::gh::ignored_checks;
use super::policy::conventional_owners;
use super::ready_gate::{NotReady, ReadyFacts, not_ready, read_ready};
use super::slots::{
    Slot, SlotState, event, event_logged, set_state, slot_of_no, tell_orchestrator, tell_worker,
};
use crate::store::stored::stored_text;
use crate::store::task_link_checks::TrunkCiKind;
use crate::swarm::Swarm;

/// `merge.ecluse-repos`: the repositories écluse lands (`owner/repo`, comma separated; empty for none).
pub const REPOS: &str = "merge.ecluse-repos";
/// `merge.ecluse-url`: where écluse's API answers.
pub const URL: &str = "merge.ecluse-url";
pub const URL_DEFAULT: &str = "http://127.0.0.1:8791";
/// The slot's head went to écluse's queue: detail, the head.
pub const QUEUED: &str = "ecluse-queued";
/// écluse, or the gates before it, refused the slot's head: detail, the head. Asked again only on a new head.
pub const REFUSED: &str = "ecluse-refused";
/// The slot's head failed the ready gate as écluse would queue it, so the slot went back to `preparing`: detail,
/// `<head> <why>`. Queued once its session marks it ready again, on that head too.
pub const NOT_READY: &str = "ecluse-not-ready";

/// Whether écluse lands `repo`'s pull requests in workspace `key`.
pub fn lane(db: &Db, key: &str, repo: &str) -> Result<bool, Error> {
    Ok(list(&stored_text(db, key, REPOS, "")?)
        .iter()
        .any(|r| r.eq_ignore_ascii_case(repo)))
}

/// What an enqueue asks écluse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub repo: String,
    pub base: String,
    pub pr: i64,
    pub head: String,
    pub title: String,
    pub message: String,
    pub requested_by: String,
}

/// écluse's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Queued (or already was): its entry id.
    Queued(i64),
    /// 409, 401, 400: écluse will not queue it, in its words.
    Refused(String),
}

/// Put `slot`'s head in écluse's queue, once per head. Every refusal is told to the orchestrator once per head; a
/// failure to reach écluse is returned, and the next round tries again.
pub async fn enqueue(s: &Swarm, exec: &Arc<dyn Exec>, slot: &Slot, now: f64) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    let Some(pr) = slot.pr else { return Ok(()) };
    {
        let db = s.db();
        if event_logged(&db, key, slot.slot_no, QUEUED, head)?
            || event_logged(&db, key, slot.slot_no, REFUSED, head)?
        {
            return Ok(());
        }
    }
    if let Some(refusal) = super::mass_deletion::gate(
        &s.db,
        exec,
        &s.github,
        key,
        slot,
        Some(head),
        "cannot be queued",
    )
    .await?
    {
        return refuse(s, slot, &refusal, now).await;
    }
    let read = read_ready(&s.db, exec, &s.github, key, &slot.repo, pr).await?;
    let view = &read.view;
    if view.head != head {
        return Ok(());
    }
    let ignored = ignored_checks(&s.db(), key)?;
    let covered =
        slot_ci(&s.db(), key, slot.slot_no)?.map_or_default(|c| c.covered_on(head).to_vec());
    if let Some(problem) = not_ready(&ReadyFacts {
        mergeable: &view.mergeable,
        rollup: &view.rollup,
        ignored: &ignored,
        required: &read.required,
        covered: &covered,
    }) {
        // Still settling on GitHub: the next round reads it again.
        if matches!(problem, NotReady::Running(_) | NotReady::MergeableUnknown) {
            return Ok(());
        }
        return unready(s, slot, &problem, now).await;
    }
    let owners = conventional_owners(&s.db(), key)?;
    let (title, message) = if owners.is_some_and(|o| required_for(&slot.repo, &o)) {
        let own = MergedPr {
            number: pr,
            title: &view.title,
            body: &view.body,
        };
        match squash_message(&own, &[]) {
            Ok(m) => (m.subject, m.body),
            Err(e) => return refuse(s, slot, &not_conventional(&slot.repo, &e), now).await,
        }
    } else {
        (format!("{} (#{pr})", view.title), String::new())
    };
    let url = stored_text(&s.db(), key, URL, URL_DEFAULT)?;
    let token_file = s.state_dir()?.ecluse_token_file();
    let Ok(token) = std::fs::read_to_string(&token_file) else {
        return refuse(
            s,
            slot,
            &format!(
                "{} is missing: write écluse's API token there (0600), the value of Secret Manager's gke-apps-ecluse-api-token",
                token_file.display()
            ),
            now,
        )
        .await;
    };
    let request = Request {
        repo: slot.repo.clone(),
        base: slot.base.clone(),
        pr,
        head: head.to_owned(),
        title,
        message,
        requested_by: format!("slot {} ({})", slot.label(), slot.session),
    };
    match post(&s.env, &url, token.trim(), &request).await? {
        Answer::Queued(id) => {
            event(&s.db(), key, slot.slot_no, now, QUEUED, head)?;
            tracing::info!(
                "overlordd: slots {key}: {} queued in écluse as entry {id}",
                slot.label()
            );
            Ok(())
        }
        Answer::Refused(why) => refuse(s, slot, &why, now).await,
    }
}

/// Ready `slot`'s head fails the ready gate ([`not_ready`]) as écluse would queue it: the slot goes back to `preparing`
/// with `problem` as its note, its session told what to fix and the orchestrator that it came back. Nothing when the
/// row changed since it was read.
async fn unready(s: &Swarm, slot: &Slot, problem: &NotReady, now: f64) -> Result<(), Error> {
    let key = slot.workspace.as_str();
    let head = slot.head_sha.as_str();
    let reason = problem.reason(head, &slot.base);
    let written = {
        let db = s.db();
        db.tx(|_| -> Result<bool, Error> {
            let Some(current) = slot_of_no(&db, key, slot.slot_no)?
                .filter(|t| t.state == SlotState::Ready && t.head_sha == head)
            else {
                return Ok(false);
            };
            let note = format!("not queued in écluse: {reason}");
            set_state(&db, &current, SlotState::Preparing, Some(&note), now)?;
            event(
                &db,
                key,
                slot.slot_no,
                now,
                NOT_READY,
                &format!("{head} {reason}"),
            )?;
            Ok(true)
        })?
    };
    if !written {
        return Ok(());
    }
    let label = slot.label();
    let body = format!(
        "écluse did not queue slot {label}, which is preparing again: {}",
        problem.refusal(&label, &slot.base, head)
    );
    if let Err(e) = tell_worker(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: its session not told: {}",
            e.message()
        );
    }
    let body = format!(
        "slot {label} (`{}`) was ready but not queued in écluse: {reason}. It is preparing until its session fixes it \
         and marks it ready again.",
        slot.name()
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {key}: {label}: not ready for écluse: nobody told: {}",
            e.message()
        );
    }
    Ok(())
}

async fn refuse(s: &Swarm, slot: &Slot, why: &str, now: f64) -> Result<(), Error> {
    event(
        &s.db(),
        &slot.workspace,
        slot.slot_no,
        now,
        REFUSED,
        &slot.head_sha,
    )?;
    let body = format!(
        "slot {} ({}) is callable but écluse lands {} and did not queue it: {why}. Nothing is retried on this head.",
        slot.label(),
        slot.name(),
        slot.repo
    );
    if let Err(e) = tell_orchestrator(&s.db, s.notify.as_ref(), slot, None, &body).await {
        tracing::warn!(
            "overlordd: slots {}: {}: écluse refusal: {}",
            slot.workspace,
            slot.label(),
            e.message()
        );
    }
    Ok(())
}

/// `POST {url}/v1/entries`, through `env`'s HTTP routes (a test answers it in process).
pub async fn post(env: &Env, url: &str, token: &str, r: &Request) -> Result<Answer, Error> {
    let body = json!({
        "repo": r.repo,
        "base": r.base,
        "pr": r.pr,
        "head_sha": r.head,
        "title": r.title,
        "message": r.message,
        "requested_by": r.requested_by,
    });
    let auth = format!("Bearer {token}");
    let headers = [
        ("content-type", "application/json"),
        ("authorization", auth.as_str()),
    ];
    let endpoint = format!("{}/v1/entries", url.trim_end_matches('/'));
    let reply = HttpClient::new(env)?
        .send("POST", &endpoint, &headers, Some(body.to_string()), None)
        .await
        .map_err(|e| Error::Unavailable(format!("écluse at {url}: {e}")))?;
    let answer: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    let said = || {
        answer
            .get("error")
            .and_then(Value::as_str)
            .map_or_else(|| reply.body.clone(), str::to_owned)
    };
    match reply.status {
        200 | 201 => answer
            .get("id")
            .and_then(Value::as_i64)
            .map(Answer::Queued)
            .ok_or_else(|| {
                Error::internal(format!(
                    "écluse queued it but named no entry: {}",
                    reply.body
                ))
            }),
        400 | 401 | 409 => Ok(Answer::Refused(said())),
        other => Err(Error::Unavailable(format!(
            "écluse answered {other}: {}",
            said()
        ))),
    }
}

/// How long a read of écluse's queues may take before it counts as unreachable.
const QUEUES_TIMEOUT: Duration = Duration::from_secs(10);

/// One queue as `GET /v1/queues` answers it (`crates/ecluse/src/api.rs` `queues_json`); fields écluse adds later are
/// ignored. Times are unix seconds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseQueue {
    pub repo: String,
    pub base: String,
    pub depth: u32,
    pub configured_depth: u32,
    pub paused: bool,
    pub halted: Option<String>,
    pub reds: u32,
    #[serde(default)]
    pub queue_checks: Vec<String>,
    /// The engine's last passes over the queue; none before the first.
    pub health: Option<EcluseHealth>,
    /// Queued, building and passed, in queue order.
    pub entries: Vec<EcluseEntry>,
    /// Landed or ejected, oldest first.
    pub recent: Vec<EcluseEntry>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseHealth {
    pub last_ok: Option<f64>,
    pub last_error: Option<String>,
}

/// One entry of a queue, as écluse's `entries` table holds it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EcluseEntry {
    pub id: i64,
    pub pr: u64,
    pub head_sha: String,
    pub title: String,
    pub requested_by: String,
    pub state: EcluseEntryState,
    pub candidate: Option<String>,
    pub build_started: Option<f64>,
    pub eject_reason: Option<EcluseEjectReason>,
    pub detail: Option<String>,
    pub created: f64,
    pub updated: f64,
    /// The queue's checks on its candidate, as écluse read them for this answer; absent from an écluse before it sent them.
    #[serde(default)]
    pub checks: Vec<EcluseCheck>,
}

/// Where an entry is: `queued → building → passed → landed`, or `ejected` from any of the first three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EcluseEntryState {
    /// Waiting for a place in the window under test.
    Queued,
    /// Its candidate (it, on the entries ahead of it) is pushed and the queue's checks run on it.
    Building,
    /// Every queue check is green on its candidate; it lands once every entry ahead of it landed.
    Passed,
    /// Merged.
    Landed,
    /// Left the queue without landing.
    Ejected,
}

/// Why an entry left the queue without landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EcluseEjectReason {
    /// A queue check is red on its candidate.
    ChecksFailed,
    /// A queue check did not finish in time.
    Timeout,
    /// It does not merge onto the entries ahead of it.
    Conflict,
    /// Its pull request's head moved after it was queued.
    HeadMoved,
    /// Its pull request was closed, or merged outside the queue.
    Closed,
    /// Taken out (API, CLI, label removed).
    Dequeued,
    /// GitHub refused the merge (a ruleset, a review it requires).
    NotMergeable,
}

/// One queue check on a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct EcluseCheck {
    pub name: String,
    pub status: EcluseCheckStatus,
    /// Where the check's run shows, when it has a page.
    #[schema(required = true)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EcluseCheckStatus {
    Pending,
    Success,
    Failure,
}

impl EcluseCheck {
    /// This check as a link's check reads it; `build_started`, when the candidate's build started, is when every
    /// check of it started.
    pub fn read(&self, build_started: Option<f64>) -> CheckRead {
        CheckRead {
            check: CiCheck {
                name: self.name.clone(),
                url: self.url.clone().unwrap_or_default(),
            },
            state: match self.status {
                EcluseCheckStatus::Pending => CheckState::Pending,
                EcluseCheckStatus::Success => CheckState::Pass,
                EcluseCheckStatus::Failure => CheckState::Fail,
            },
            queued: false,
            started: build_started,
            finished: None,
        }
    }
}

/// `GET {url}/v1/queues`, through `env`'s HTTP routes (a test answers it in process). Unreachable, a status other than
/// 200 and an answer that does not fit are [`Error::Unavailable`], in words the user can act on.
pub async fn queues(env: &Env, url: &str, token: &str) -> Result<Vec<EcluseQueue>, Error> {
    let auth = format!("Bearer {token}");
    let endpoint = format!("{}/v1/queues", url.trim_end_matches('/'));
    let reply = HttpClient::new(env)?
        .send(
            "GET",
            &endpoint,
            &[("authorization", auth.as_str())],
            None,
            Some(QUEUES_TIMEOUT),
        )
        .await
        .map_err(|e| Error::Unavailable(format!("écluse at {url}: {e}")))?;
    if reply.status != 200 {
        let said = serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or(reply.body);
        return Err(Error::Unavailable(format!(
            "écluse answered {}: {said}",
            reply.status
        )));
    }
    serde_json::from_str(&reply.body)
        .map_err(|e| Error::Unavailable(format!("écluse's queues do not fit: {e}")))
}

/// What workspace `key` sees of écluse: nothing when `merge.ecluse-repos` names no repository, else the queues of
/// those repositories, or why écluse could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceQueues {
    NotConfigured,
    Unreadable(String),
    Read(Vec<EcluseQueue>),
}

/// Workspace `key`'s écluse queues: read with the host's token at the workspace's `merge.ecluse-url`, kept to the
/// repositories its `merge.ecluse-repos` names.
pub async fn workspace_queues(
    db: &std::sync::Mutex<Db>,
    env: &Env,
    key: &str,
) -> Result<WorkspaceQueues, Error> {
    let (repos, url) = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            list(&stored_text(&db, key, REPOS, "")?),
            stored_text(&db, key, URL, URL_DEFAULT)?,
        )
    };
    if repos.is_empty() {
        return Ok(WorkspaceQueues::NotConfigured);
    }
    let token_file = overlord_core::state::StateDir::resolve(env)?.ecluse_token_file();
    let Ok(token) = std::fs::read_to_string(&token_file) else {
        return Ok(WorkspaceQueues::Unreadable(format!(
            "no écluse token on this host ({})",
            token_file.display()
        )));
    };
    Ok(match queues(env, &url, token.trim()).await {
        Ok(all) => WorkspaceQueues::Read(
            all.into_iter()
                .filter(|q| repos.iter().any(|r| r.eq_ignore_ascii_case(&q.repo)))
                .collect(),
        ),
        Err(e) => WorkspaceQueues::Unreadable(e.message().to_owned()),
    })
}

/// How long a queue build still running is read after its slot left: écluse keeps a finished entry in `recent` for a
/// while, and the bar should end on its verdict.
const QUEUE_BUILD_WATCH_SECONDS: f64 = 86_400.0;

/// Whether this round reads écluse for workspace `key`: one of `slots` (its live slots) is of a repository in the lane,
/// or a link's queue build recorded within [`QUEUE_BUILD_WATCH_SECONDS`] still runs. Never with no lane at all.
pub fn queue_builds_watched(db: &Db, key: &str, slots: &[Slot], now: f64) -> Result<bool, Error> {
    let repos = list(&stored_text(db, key, REPOS, "")?);
    if repos.is_empty() {
        return Ok(false);
    }
    if slots
        .iter()
        .any(|t| repos.iter().any(|r| r.eq_ignore_ascii_case(&t.repo)))
    {
        return Ok(true);
    }
    crate::store::task_link_checks::trunk_running(
        db,
        key,
        TrunkCiKind::Queue,
        now - QUEUE_BUILD_WATCH_SECONDS,
    )
}

/// Read workspace `key`'s écluse queues once and record, for each pull request with a candidate, its candidate's
/// checks as its link's `queue` trunk CI: an entry still in the queue over a finished one of the same pull request, a
/// newer finished one over an older. A queue écluse could not be read leaves every row as it was, and is logged.
pub async fn record_queue_builds(s: &Swarm, key: &str, now: f64) {
    let queues = match workspace_queues(&s.db, &s.env, key).await {
        Ok(WorkspaceQueues::Read(queues)) => queues,
        Ok(WorkspaceQueues::NotConfigured) => return,
        Ok(WorkspaceQueues::Unreadable(why)) => {
            tracing::info!("overlordd: slots {key}: écluse queue builds: {why}");
            return;
        }
        Err(e) => {
            tracing::info!(
                "overlordd: slots {key}: écluse queue builds: {}",
                e.message()
            );
            return;
        }
    };
    let mut latest: BTreeMap<(String, u64), &EcluseEntry> = BTreeMap::new();
    for q in &queues {
        // `recent` is newest first: walked oldest first, so a newer finished build, then a live entry, overwrites it.
        for entry in q.recent.iter().rev().chain(&q.entries) {
            if entry.candidate.is_some() {
                latest.insert((q.repo.to_lowercase(), entry.pr), entry);
            }
        }
    }
    let db = s.db();
    for ((repo, pr), entry) in latest {
        let Some(candidate) = entry.candidate.as_deref() else {
            continue;
        };
        let recorded = i64::try_from(pr)
            .map_err(Error::internal)
            .and_then(|pr| crate::store::task_links::link_of_pr(&db, key, &repo, pr, None))
            .and_then(|link| {
                let Some(link_id) = link else { return Ok(()) };
                let reads: Vec<CheckRead> = entry
                    .checks
                    .iter()
                    .map(|c| c.read(entry.build_started))
                    .collect();
                crate::store::task_link_checks::record_trunk(
                    &db,
                    key,
                    link_id,
                    TrunkCiKind::Queue,
                    candidate,
                    &reads,
                    now,
                )
            });
        if let Err(e) = recorded {
            tracing::warn!(
                "overlordd: slots {key}: écluse queue build of {repo}#{pr}: {}",
                e.message()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use std::sync::{Arc, Mutex};

    use overlord_core::http::{HttpRoute, HttpRoutes};

    use super::*;

    /// Each request écluse got: its `authorization` header and its body.
    type Got = Arc<Mutex<Vec<(String, Value)>>>;

    /// An environment where `http://ecluse.test` answers `status` with `reply`, keeping each request it got.
    fn routed(status: u16, reply: Value) -> (Env, Got) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&got);
        let routes = HttpRoutes::sealed().with(
            "http://ecluse.test",
            HttpRoute::from_fn(move |req: http::Request<Vec<u8>>| {
                let auth = req
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                kept.lock()
                    .unwrap()
                    .push((auth, serde_json::from_slice(req.body()).unwrap()));
                http::Response::builder()
                    .status(status)
                    .header("content-type", "application/json")
                    .body(reply.to_string().into_bytes())
                    .unwrap()
            }),
        );
        (Env::empty().with_http_routes(routes), got)
    }

    fn request() -> Request {
        Request {
            repo: "Les-Sherpas/mimic".into(),
            base: "main".into(),
            pr: 12,
            head: "abc".into(),
            title: "feat(x): y (#12)".into(),
            message: "Changelog: fix(db): z".into(),
            requested_by: "slot #3 (s)".into(),
        }
    }

    #[tokio::test]
    async fn a_queued_entry_answers_its_id_and_the_request_carries_the_token_and_squash_message() {
        let (env, got) = routed(201, json!({"id": 7, "state": "queued"}));
        assert_eq!(
            post(&env, "http://ecluse.test/", "tok", &request())
                .await
                .unwrap(),
            Answer::Queued(7)
        );
        let (auth, sent) = got.lock().unwrap()[0].clone();
        assert_eq!(auth, "Bearer tok");
        assert_eq!(
            (sent["head_sha"].as_str(), sent["pr"].as_i64()),
            (Some("abc"), Some(12))
        );
        assert_eq!(sent["message"], "Changelog: fix(db): z");
    }

    #[tokio::test]
    async fn a_refusal_is_ecluses_reason_and_an_outage_is_an_error_to_retry() {
        let (env, _) = routed(
            409,
            json!({"error": "the queue Les-Sherpas/mimic#main is halted: tree"}),
        );
        assert_eq!(
            post(&env, "http://ecluse.test", "tok", &request())
                .await
                .unwrap(),
            Answer::Refused("the queue Les-Sherpas/mimic#main is halted: tree".into())
        );
        let (env, _) = routed(503, json!({"error": "busy"}));
        assert!(matches!(
            post(&env, "http://ecluse.test", "tok", &request()).await,
            Err(Error::Unavailable(_))
        ));
        let (env, _) = routed(201, json!({}));
        assert!(matches!(
            post(&env, "http://elsewhere.test", "tok", &request()).await,
            Err(Error::Unavailable(_))
        ));
    }

    #[test]
    fn a_repository_is_in_the_lane_once_named_in_any_case() {
        use crate::store::workspaces::{WorkspaceFields, init_workspace};
        let db = overlord_db::testdb();
        init_workspace(&db, "/k", "K", 0.0, &WorkspaceFields::default()).unwrap();
        assert!(!lane(&db, "/k", "Les-Sherpas/mimic").unwrap());
        crate::store::stored::store_value(&db, "/k", REPOS, "les-sherpas/MIMIC, o/r", 0.0).unwrap();
        assert!(lane(&db, "/k", "Les-Sherpas/mimic").unwrap());
        assert!(!lane(&db, "/k", "Les-Sherpas/overlord").unwrap());
    }
}
