//! The écluse lane: a repository named in `merge.ecluse-repos` lands through écluse, the merge queue
//! (`crates/ecluse`), never through a call. Everything up to `ready` is unchanged (order, attach, review, checks).
//! Then:
//!
//! - **enqueue**: the round a slot is callable (ready, approved or low-risk, green; [`super::callable`]) overlordd puts
//!   its pull request in écluse's queue (`POST /v1/entries`, pinned to the head) instead of telling the orchestrator to
//!   call it, once per head ([`QUEUED`]). The mass-deletion gate runs first, and the squash title and body are the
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

use std::sync::Arc;

use overlord_core::conventional::{required_for, squash_message};
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use serde_json::{Value, json};

use super::attach::{not_conventional, read_now};
use super::facts::list;
use super::policy::conventional_owners;
use super::slots::{Slot, event, event_logged, tell_orchestrator};
use crate::store::stored::stored_text;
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
    let view = read_now(&s.db, exec, &s.github, key, &slot.repo, pr).await?;
    if view.head != head {
        return Ok(());
    }
    let owners = conventional_owners(&s.db(), key)?;
    let (title, message) = if owners.is_some_and(|o| required_for(&slot.repo, &o)) {
        match squash_message(&view.merged_as(pr), &[]) {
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
