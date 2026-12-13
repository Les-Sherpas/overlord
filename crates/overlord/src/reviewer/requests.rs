//! The reviewer pool's request queue.

use std::cmp::Ordering;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension, params};

use crate::merge::ci::head_is_red;
use crate::merge::slots::{
    Verdict, event, reassign_reviewer_of_pr, reviewed_slot_of_pr, verdict_on,
};
use crate::store::sessions::main_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Merge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestState {
    Waiting,
    Assigned,
    Closed,
}

impl RequestState {
    fn from_db(s: &str) -> Result<RequestState, Error> {
        match s {
            "waiting" => Ok(RequestState::Waiting),
            "assigned" => Ok(RequestState::Assigned),
            "closed" => Ok(RequestState::Closed),
            other => Err(Error::internal(format!(
                "unknown review_requests.state: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewRequest {
    pub id: i64,
    pub workspace: String,
    pub kind: RequestKind,
    pub slug: String,
    pub repo: Option<String>,
    pub pr: Option<i64>,
    pub sha: Option<String>,
    pub author: Option<String>,
    pub pinned: Option<String>,
    pub reviewer: Option<String>,
    pub seq: f64,
    pub state: RequestState,
    pub subject: String,
    pub body: String,
    pub created_ts: f64,
    pub assigned_ts: Option<f64>,
    pub closed_ts: Option<f64>,
    pub note: String,
    /// When the main session was told this request waited past `reviewers.queue-minutes`; none until then.
    pub escalated_ts: Option<f64>,
    /// When it went back to the queue after a reviewer let it go; its wait counts from there.
    pub requeued_ts: Option<f64>,
    /// When its reviewer was nudged to record a verdict; none until then, and again none once it is taken back.
    pub nudged_ts: Option<f64>,
    /// The reviewers that held it and gave no verdict: it is not handed to them again while another one lives.
    pub passed_over: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub subject: String,
    pub body: String,
}

const COLUMNS: &str = "id, workspace, kind, slug, repo, pr, sha, author, pinned, reviewer, seq, state, subject, body, created_ts, assigned_ts, closed_ts, note, escalated_ts, requeued_ts, nudged_ts, passed_over";

fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewRequest> {
    let kind_s: String = r.get(2)?;
    let state_s: String = r.get(11)?;
    let kind = match kind_s.as_str() {
        "merge" => RequestKind::Merge,
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                format!("unknown review_requests.kind: {other}").into(),
            ));
        }
    };
    let state = RequestState::from_db(&state_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            11,
            rusqlite::types::Type::Text,
            e.message().to_owned().into(),
        )
    })?;
    Ok(ReviewRequest {
        id: r.get(0)?,
        workspace: r.get(1)?,
        kind,
        slug: r.get(3)?,
        repo: r.get(4)?,
        pr: r.get(5)?,
        sha: r.get(6)?,
        author: r.get(7)?,
        pinned: r.get(8)?,
        reviewer: r.get(9)?,
        seq: r.get(10)?,
        state,
        subject: r.get(12)?,
        body: r.get(13)?,
        created_ts: r.get(14)?,
        assigned_ts: r.get(15)?,
        closed_ts: r.get(16)?,
        note: r.get(17)?,
        escalated_ts: r.get(18)?,
        requeued_ts: r.get(19)?,
        nudged_ts: r.get(20)?,
        passed_over: {
            let text: String = r.get(21)?;
            serde_json::from_str(&text).unwrap_or_else(|e| {
                // One bad row must not fail every read of the queue: it reads as passing nobody over.
                tracing::info!("review_requests.passed_over {text:?} reads as none: {e}");
                Vec::new()
            })
        },
    })
}

pub fn describe_request(r: &ReviewRequest) -> String {
    let repo = r.repo.as_deref().unwrap_or("");
    let pr = r.pr.unwrap_or(0);
    let sha = r.sha.as_deref().unwrap_or("");
    let short: String = sha.chars().take(7).collect();
    format!("{repo}#{pr} {short}")
}

/// The open (`waiting` or `assigned`) request for this head of the PR, if any.
pub fn open_merge_request(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<ReviewRequest>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM review_requests
        WHERE workspace=?1 AND kind='merge' AND repo=lower(?2) AND pr=?3 AND sha=?4 AND state != 'closed'
        ORDER BY id LIMIT 1"
    );
    Ok(db
        .conn()
        .query_row(&sql, params![key, repo, pr, sha], map_row)
        .optional()?)
}

/// Whether `name` is one of the workspace's pool reviewers.
pub fn is_pool_reviewer(db: &Db, key: &str, name: &str) -> Result<bool, Error> {
    let found: Option<String> = db
        .conn()
        .query_row(
            "SELECT name FROM sessions WHERE workspace=?1 AND name=?2 AND profile='reviewer' LIMIT 1",
            params![key, name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Whether `name` is a pool reviewer that can take a review now: its pane is up and it is not retired.
pub fn is_live_reviewer(db: &Db, key: &str, name: &str) -> Result<bool, Error> {
    let found: Option<String> = db
        .conn()
        .query_row(
            "SELECT name FROM sessions
             WHERE workspace=?1 AND name=?2 AND profile='reviewer' AND pane IS NOT NULL AND retired_ts IS NULL
             LIMIT 1",
            params![key, name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

struct LastRequest {
    reviewer: Option<String>,
    pinned: Option<String>,
    assigned_ts: Option<f64>,
}

/// The reviewer that still owns the PR: its last request's, alive, with no verdict on the PR since it took it.
fn owner_of(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    last: Option<&LastRequest>,
) -> Result<Option<String>, Error> {
    let Some(LastRequest {
        reviewer: Some(reviewer),
        assigned_ts: Some(taken),
        ..
    }) = last
    else {
        return Ok(None);
    };
    if !is_live_reviewer(db, key, reviewer)? {
        return Ok(None);
    }
    let verdicted: Option<i64> = db
        .conn()
        .query_row(
            "SELECT id FROM merge_reviews WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND reviewer=?4 AND ts >= ?5 LIMIT 1",
            params![key, repo, pr, reviewer, taken],
            |r| r.get(0),
        )
        .optional()?;
    Ok(verdicted.is_none().then(|| reviewer.clone()))
}

/// The reviewer a new head's request waits for, or `None` for any idle one: a pool reviewer named at enqueue other
/// than the last one, else the PR's owner (it keeps the PR until it verdicts or dies), else the last pin.
pub fn pin_for(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    reviewer: Option<&str>,
) -> Result<Option<String>, Error> {
    let last: Option<LastRequest> = db
        .conn()
        .query_row(
            "SELECT reviewer, pinned, assigned_ts FROM review_requests
             WHERE workspace=?1 AND kind='merge' AND repo=lower(?2) AND pr=?3
             ORDER BY id DESC LIMIT 1",
            params![key, repo, pr],
            |r| {
                Ok(LastRequest {
                    reviewer: r.get(0)?,
                    pinned: r.get(1)?,
                    assigned_ts: r.get(2)?,
                })
            },
        )
        .optional()?;
    let named = match reviewer {
        Some(name) if is_pool_reviewer(db, key, name)? => Some(name),
        _ => None,
    };
    let last_reviewer = last.as_ref().and_then(|l| l.reviewer.as_deref());
    if let Some(name) = named
        && Some(name) != last_reviewer
    {
        return Ok(Some(name.to_owned()));
    }
    if let Some(owner) = owner_of(db, key, repo, pr, last.as_ref())? {
        return Ok(Some(owner));
    }
    Ok(last.and_then(|l| l.pinned))
}

#[derive(Debug, Clone, Copy)]
pub struct MergeAsk<'a> {
    pub slug: &'a str,
    pub repo: &'a str,
    pub pr: i64,
    pub sha: &'a str,
    pub author: Option<&'a str>,
    pub pinned: Option<&'a str>,
}

/// Ask the pool to review one head of a merge slot; the open request for that head when there is one. A new head
/// supersedes every older open request for the same pull request: those close at once, so no reviewer spends a round
/// on a head that is no longer the PR's, and the new request's ask says which it replaces.
pub fn request_merge(
    db: &Db,
    key: &str,
    r: MergeAsk<'_>,
    ask: &Ask,
    now: f64,
) -> Result<ReviewRequest, Error> {
    db.atomically(|| -> Result<_, Error> {
        if let Some(existing) = open_merge_request(db, key, r.repo, r.pr, r.sha)? {
            return Ok(existing);
        }
        let stale = open_requests_of_pr(db, key, r.repo, r.pr)?;
        let body = if stale.is_empty() {
            ask.body.clone()
        } else {
            let heads: Vec<String> = stale.iter().map(describe_request).collect();
            format!(
                "{}\n\nThis replaces the review of an older head of the same pull request ({}): drop it, it is closed.",
                ask.body,
                heads.join(", ")
            )
        };
        let max_seq: Option<f64> = db.conn().query_row(
            "SELECT MAX(seq) FROM review_requests WHERE workspace=?1",
            [key],
            |row| row.get(0),
        )?;
        let seq = max_seq.unwrap_or(0.0) + 1.0;
        db.conn().execute(
            "INSERT INTO review_requests
             (workspace, kind, slug, repo, pr, sha, author, pinned, seq, subject, body, created_ts)
             VALUES (?1, 'merge', ?2, lower(?3), ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                key,
                r.slug,
                r.repo,
                r.pr,
                r.sha,
                r.author,
                r.pinned,
                seq,
                ask.subject,
                body,
                now
            ],
        )?;
        let id = db.conn().last_insert_rowid();
        for old in &stale {
            close_request(db, key, old, &format!("superseded by request {id}"), now)?;
        }
        let sql = format!("SELECT {COLUMNS} FROM review_requests WHERE id=?1");
        Ok(db.conn().query_row(&sql, [id], map_row)?)
    })
}

/// The open requests for any head of `repo#pr`.
fn open_requests_of_pr(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<Vec<ReviewRequest>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM review_requests
         WHERE workspace=?1 AND kind='merge' AND repo=lower(?2) AND pr=?3 AND state != 'closed'
         ORDER BY seq, id"
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt
        .query_map(params![key, repo, pr], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The workspace's open requests in FIFO order: assigned and waiting alike.
pub fn open_requests(db: &Db, key: &str) -> Result<Vec<ReviewRequest>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM review_requests WHERE workspace=?1 AND state != 'closed' ORDER BY seq, id"
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt
        .query_map([key], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every request `reviewer` holds, the one it was handed first leading: a pinned request is handed to its reviewer
/// while it is still on another, and its omp reads it after its turn.
pub fn held_requests(db: &Db, key: &str, reviewer: &str) -> Result<Vec<ReviewRequest>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM review_requests WHERE workspace=?1 AND state='assigned' AND reviewer=?2
         ORDER BY assigned_ts, id"
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt
        .query_map(params![key, reviewer], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The request `reviewer` holds first, with when its review could begin: the later of its assignment and the close of
/// the reviewer's previous request. A pinned request is assigned while its reviewer is still on another, so its own
/// assignment time says nothing about how long the reviewer has been at it.
pub fn first_held(
    db: &Db,
    key: &str,
    reviewer: &str,
) -> Result<Option<(ReviewRequest, f64)>, Error> {
    let Some(first) = held_by(db, key, reviewer)? else {
        return Ok(None);
    };
    let assigned = first.assigned_ts.unwrap_or(first.created_ts);
    let last_closed: Option<f64> = db.conn().query_row(
        "SELECT MAX(closed_ts) FROM review_requests WHERE workspace=?1 AND reviewer=?2 AND state='closed'",
        params![key, reviewer],
        |row| row.get(0),
    )?;
    Ok(Some((
        first,
        last_closed.map_or(assigned, |c| c.max(assigned)),
    )))
}

/// The request `reviewer` holds first, if any.
pub fn held_by(db: &Db, key: &str, reviewer: &str) -> Result<Option<ReviewRequest>, Error> {
    Ok(held_requests(db, key, reviewer)?.into_iter().next())
}

/// The `waiting` requests older than `queue_minutes` that the main session was not told of yet, oldest first.
pub fn due_for_escalation(
    db: &Db,
    key: &str,
    queue_minutes: i64,
    now: f64,
) -> Result<Vec<ReviewRequest>, Error> {
    Ok(open_requests(db, key)?
        .into_iter()
        .filter(|r| {
            r.state == RequestState::Waiting
                && r.escalated_ts.is_none()
                && waited_minutes(r, now) >= queue_minutes
        })
        .collect())
}

/// Whole minutes `r` has waited since it was asked, or since it went back to the queue.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "whole minutes elapsed, floored, for a threshold and a line a session reads"
)]
pub fn waited_minutes(r: &ReviewRequest, now: f64) -> i64 {
    let since = r.requeued_ts.unwrap_or(r.created_ts);
    ((now - since).max(0.0) / 60.0).floor() as i64
}

/// Whether any request has waited past `queue_minutes` for a reviewer, told or not: the pool is short of one.
pub fn queue_is_starved(db: &Db, key: &str, queue_minutes: i64, now: f64) -> Result<bool, Error> {
    Ok(open_requests(db, key)?
        .iter()
        .any(|r| r.state == RequestState::Waiting && waited_minutes(r, now) >= queue_minutes))
}

/// Record that the main session was told `request_id` waited too long.
pub fn mark_escalated(db: &Db, request_id: i64, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE review_requests SET escalated_ts=?1 WHERE id=?2 AND state='waiting'",
        params![now, request_id],
    )?;
    Ok(())
}

/// How long the open request for this head of the PR has waited for a reviewer, as of `now`; none unless it waits.
pub fn waiting_for_reviewer(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
    now: f64,
) -> Result<Option<i64>, Error> {
    Ok(open_merge_request(db, key, repo, pr, sha)?
        .filter(|r| r.state == RequestState::Waiting)
        .map(|r| waited_minutes(&r, now)))
}

fn close_request(db: &Db, key: &str, r: &ReviewRequest, note: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE review_requests SET state='closed', closed_ts=?1, note=?2 WHERE id=?3",
        params![now, note, r.id],
    )?;
    if r.state == RequestState::Assigned
        && let Some(reviewer) = r.reviewer.as_deref()
    {
        db.conn().execute(
            "UPDATE sessions SET idle_ts=?1 WHERE workspace=?2 AND name=?3 AND profile='reviewer'",
            params![now, key, reviewer],
        )?;
    }
    Ok(())
}

fn settled(db: &Db, key: &str, r: &ReviewRequest) -> Result<Option<String>, Error> {
    let repo = r.repo.as_deref().unwrap_or("");
    let pr = r.pr.unwrap_or(0);
    // A slot merged ahead of its review keeps its request open: the verdict follows the merge.
    let Some(ticket) = reviewed_slot_of_pr(db, key, repo, pr)? else {
        return Ok(Some("the slot closed".to_owned()));
    };
    if Some(ticket.head_sha.as_str()) != r.sha.as_deref() {
        return Ok(Some("the head moved".to_owned()));
    }
    if let Some(v) = verdict_on(
        db,
        key,
        &ticket.repo,
        ticket.pr.unwrap_or(0),
        &ticket.head_sha,
    )? {
        let main_session = main_name(db, key)?;
        if Some(v.reviewer.as_str()) == r.reviewer.as_deref()
            || Some(v.reviewer.as_str()) == ticket.reviewer.as_deref()
            || v.reviewer == main_session
        {
            let word = match v.verdict {
                Verdict::Approved => "approved",
                Verdict::Changes => "changes",
            };
            return Ok(Some(format!("{word} by {}", v.reviewer)));
        }
    }
    Ok(None)
}

/// Close every open request whose facts ended. Returns `<what>: <why>` per request closed.
pub fn settle(db: &Db, key: &str, now: f64) -> Result<Vec<String>, Error> {
    let out = db.atomically(|| -> Result<_, Error> {
        let mut out = Vec::new();
        for r in open_requests(db, key)? {
            if let Some(why) = settled(db, key, &r)? {
                close_request(db, key, &r, &why, now)?;
                out.push(format!("{}: {why}", describe_request(&r)));
            }
        }
        Ok(out)
    })?;
    if !out.is_empty() {
        // A closed request frees its reviewer: the pool's own pass hands the next one out, so it runs now instead of
        // at the round's own wait. Published only when something closed: a no-op settle wakes nothing.
        crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::ReviewMoved);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleReviewer {
    pub session: String,
    pub slot: String,
}

/// The pool's live reviewers holding no request, longest idle first (then the lower slot).
pub fn idle_reviewers(db: &Db, key: &str) -> Result<Vec<IdleReviewer>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name, instance, idle_ts FROM sessions r
         WHERE workspace=?1 AND profile='reviewer' AND pane IS NOT NULL
           AND NOT EXISTS (
               SELECT 1 FROM review_requests q
               WHERE q.workspace=r.workspace AND q.state='assigned' AND q.reviewer=r.name
           )",
    )?;
    let mut rows: Vec<(String, String, f64)> = stmt
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.sort_by(|a, b| {
        a.2.total_cmp(&b.2).then_with(|| {
            let sa = a.1.parse::<i64>().unwrap_or(0);
            let sb = b.1.parse::<i64>().unwrap_or(0);
            sa.cmp(&sb).then(Ordering::Equal)
        })
    });
    Ok(rows
        .into_iter()
        .map(|(session, slot, _)| IdleReviewer { session, slot })
        .collect())
}

#[derive(Debug, Clone)]
pub struct Assignment {
    pub request: ReviewRequest,
    pub reviewer: String,
}

/// Hand each waiting request to a reviewer. A request pinned to a live reviewer goes to that one whatever it holds: its
/// omp reads the ask after its turn, so a pin never waits for an idle slot (pinned requests are placed before the
/// rest, so they never take the idle reviewer an unpinned one would have). Every other request goes, in FIFO order, to
/// the longest-idle reviewer that is not its author.
pub fn assign(db: &Db, key: &str, now: f64) -> Result<Vec<Assignment>, Error> {
    let made = db.atomically(|| -> Result<_, Error> {
        let mut idle = idle_reviewers(db, key)?;
        let mut made = Vec::new();
        let mut waiting: Vec<(ReviewRequest, Option<String>)> = Vec::new();
        for r in open_requests(db, key)? {
            if r.state != RequestState::Waiting {
                continue;
            }
            // A head whose checks are red is not worth a reviewer's round: it waits until its checks are green.
            if let (Some(repo), Some(pr), Some(sha)) = (r.repo.as_deref(), r.pr, r.sha.as_deref())
                && head_is_red(db, key, repo, pr, sha)?
            {
                continue;
            }
            // A pin on a dead or retired reviewer, or on the author, holds nothing.
            let pin = match r.pinned.as_deref() {
                Some(p) if Some(p) != r.author.as_deref() && is_live_reviewer(db, key, p)? => {
                    Some(p.to_owned())
                }
                _ => None,
            };
            waiting.push((r, pin));
        }
        waiting.sort_by_key(|(_, pin)| pin.is_none());
        for (mut r, pin) in waiting {
            let chosen = if let Some(p) = pin {
                idle.retain(|c| c.session != p);
                p
            } else {
                // A reviewer that held this request and gave no verdict is passed over while another one lives; a
                // pool with no other live reviewer hands it back to them rather than let the review wait for nobody.
                let passed: &[String] = if has_other_live_reviewer(db, key, &r)? {
                    &r.passed_over
                } else {
                    &[]
                };
                let Some(at) = idle.iter().position(|c| {
                    Some(c.session.as_str()) != r.author.as_deref() && !passed.contains(&c.session)
                }) else {
                    continue;
                };
                idle.remove(at).session
            };
            db.conn().execute(
                "UPDATE review_requests SET state='assigned', reviewer=?1, assigned_ts=?2, nudged_ts=NULL, note='' WHERE id=?3",
                params![chosen, now, r.id],
            )?;
            if let (Some(repo), Some(pr)) = (r.repo.as_deref(), r.pr) {
                reassign_reviewer_of_pr(db, key, repo, pr, Some(&chosen), now)?;
                if let Some(s) = reviewed_slot_of_pr(db, key, repo, pr)? {
                    event(
                        db,
                        key,
                        s.slot_no,
                        now,
                        "review-asked",
                        r.sha.as_deref().unwrap_or(""),
                    )?;
                }
            }
            r.assigned_ts = Some(now);
            r.reviewer = Some(chosen.clone());
            r.state = RequestState::Assigned;
            made.push(Assignment {
                request: r,
                reviewer: chosen,
            });
        }
        Ok(made)
    })?;
    if !made.is_empty() {
        // A request handed out holds a reviewer: the queue's own wait (`QUEUE_MINUTES`) now starts from this, so the
        // passes that weigh a held review run now instead of at the round's own wait.
        crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::ReviewMoved);
    }
    Ok(made)
}

/// Take an assigned request back to the head of the queue.
pub fn take_back(db: &Db, key: &str, id: i64, now: f64, why: &str) -> Result<(), Error> {
    db.atomically(|| -> Result<_, Error> {
        let sql = format!("SELECT {COLUMNS} FROM review_requests WHERE id=?1");
        let Some(r) = db.conn().query_row(&sql, [id], map_row).optional()? else {
            return Ok(());
        };
        if r.state != RequestState::Assigned {
            return Ok(());
        }
        let min_seq: Option<f64> = db.conn().query_row(
            "SELECT MIN(seq) FROM review_requests WHERE workspace=?1 AND state != 'closed'",
            [key],
            |row| row.get(0),
        )?;
        let head = min_seq.unwrap_or(1.0) - 1.0;
        db.conn().execute(
            "UPDATE review_requests
             SET state='waiting', reviewer=NULL, assigned_ts=NULL, nudged_ts=NULL, seq=?1, note=?2,
                 requeued_ts=?5, escalated_ts=NULL,
                 pinned=CASE WHEN pinned=?3 THEN NULL ELSE pinned END
             WHERE id=?4",
            params![head, why, r.reviewer, r.id, now],
        )?;
        if let (Some(repo), Some(pr), Some(reviewer)) =
            (r.repo.as_deref(), r.pr, r.reviewer.as_deref())
            && let Some(s) = reviewed_slot_of_pr(db, key, repo, pr)?
        {
            db.conn().execute(
                "UPDATE merge_slot SET reviewer=NULL, updated_ts=?1
                 WHERE workspace=?2 AND slot_no=?3 AND reviewer=?4",
                params![now, key, s.slot_no, reviewer],
            )?;
            event(
                db,
                key,
                s.slot_no,
                now,
                "reviewer-dropped",
                &format!("{reviewer}: {why}"),
            )?;
        }
        Ok(())
    })
}

/// What [`take_back_silent`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilentTakeBack {
    /// Taken back for the first time: the main session is told.
    First,
    /// Taken back again after an earlier take-back: already told.
    Again,
    /// Not taken back: closed, waiting, or held by another reviewer than the one judged idle.
    Moved,
}

/// Take an assigned request back because its reviewer gave no verdict, and pass that reviewer over for it. Acts only
/// while the reviewer `request` was read with still holds it.
pub fn take_back_silent(
    db: &Db,
    key: &str,
    request: &ReviewRequest,
    now: f64,
    why: &str,
) -> Result<SilentTakeBack, Error> {
    db.atomically(|| -> Result<_, Error> {
        let sql = format!("SELECT {COLUMNS} FROM review_requests WHERE id=?1");
        let Some(current) = db
            .conn()
            .query_row(&sql, [request.id], map_row)
            .optional()?
        else {
            return Ok(SilentTakeBack::Moved);
        };
        let (Some(reviewer), RequestState::Assigned) = (current.reviewer.clone(), current.state)
        else {
            return Ok(SilentTakeBack::Moved);
        };
        if request.reviewer.as_deref() != Some(reviewer.as_str()) {
            return Ok(SilentTakeBack::Moved);
        }
        // A verdict recorded since the pass read the request settles it: it is not taken back from its reviewer.
        if settled(db, key, &current)?.is_some() {
            return Ok(SilentTakeBack::Moved);
        }
        let again = if current.passed_over.is_empty() {
            SilentTakeBack::First
        } else {
            SilentTakeBack::Again
        };
        let mut passed = current.passed_over;
        if !passed.contains(&reviewer) {
            passed.push(reviewer);
        }
        db.conn().execute(
            "UPDATE review_requests SET passed_over=?1 WHERE id=?2",
            params![
                serde_json::to_string(&passed).map_err(Error::internal)?,
                current.id
            ],
        )?;
        take_back(db, key, current.id, now, why)?;
        Ok(again)
    })
}

/// Record that `reviewer` was nudged to record its verdict on `request_id`; nothing when the request moved on to
/// another reviewer since it was read.
pub fn mark_nudged(db: &Db, request_id: i64, reviewer: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE review_requests SET nudged_ts=?1 WHERE id=?2 AND state='assigned' AND reviewer=?3",
        params![now, request_id, reviewer],
    )?;
    Ok(())
}

/// Whether the pool has a live reviewer other than the ones `request` was passed over, and its author.
fn has_other_live_reviewer(db: &Db, key: &str, request: &ReviewRequest) -> Result<bool, Error> {
    if request.passed_over.is_empty() {
        return Ok(true);
    }
    let mut stmt = db.conn().prepare(
        "SELECT name FROM sessions
         WHERE workspace=?1 AND profile='reviewer' AND pane IS NOT NULL AND retired_ts IS NULL",
    )?;
    let names = stmt
        .query_map([key], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names
        .iter()
        .any(|n| !request.passed_over.contains(n) && Some(n.as_str()) != request.author.as_deref()))
}

/// Who holds the review of one head of a pull request.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldReview {
    pub reviewer: String,
    /// When its reviewer began on it; none while it is queued behind the reviewer's current review.
    pub since: Option<f64>,
}

/// Who holds the review of this head of a pull request: its open, assigned request.
pub fn held_review(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<HeldReview>, Error> {
    let Some(request) = open_merge_request(db, key, repo, pr, sha)? else {
        return Ok(None);
    };
    let (RequestState::Assigned, Some(reviewer)) = (request.state, request.reviewer.clone()) else {
        return Ok(None);
    };
    let since = first_held(db, key, &reviewer)?
        .filter(|(first, _)| first.id == request.id)
        .map(|(_, since)| since);
    Ok(Some(HeldReview { reviewer, since }))
}

/// Take back every request `reviewer` holds; returns what was taken back.
pub fn take_back_from(
    db: &Db,
    key: &str,
    reviewer: &str,
    now: f64,
    why: &str,
) -> Result<Vec<String>, Error> {
    let mut back = Vec::new();
    for held in held_requests(db, key, reviewer)? {
        take_back(db, key, held.id, now, why)?;
        back.push(describe_request(&held));
    }
    Ok(back)
}
