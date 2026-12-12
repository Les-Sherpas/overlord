//! A reviewer that holds a review and says nothing. A reviewer whose turn ended (idle, its child running) with no
//! verdict on its request's head for `reviewers.idle-held-minutes` is nudged once to record it; after the same time
//! again with still no verdict the request is taken back, the reviewer is passed over for it, and the main session is
//! told once per request. A verdict closes the request first ([`settle`]), so it settles every step. A reviewer at
//! work is never touched here: the supervisor's stagnation pass reports one that works too long
//! (`supervisor::stagnation`).
//!
//! The idle clock starts when a pass first sees the reviewer idle on its request and restarts each time it is seen
//! working, so it lives in [`PoolMemory`]; the nudge is stored on the request (`nudged_ts`), so a restart never nudges
//! twice.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_db::Db;

use super::pool::{PoolMemory, PoolOps};
use super::requests::{
    RequestState, ReviewRequest, SilentTakeBack, describe_request, mark_nudged, open_requests,
    settle, take_back_silent,
};
use crate::config::stored::{IDLE_HELD_MINUTES, IDLE_HELD_SETTING};
use crate::merge::slots::minutes;
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::store::sessions::read_session;
use crate::store::stored::stored_int;
use crate::store::workspaces::is_stopped;

fn locked(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the pass nudged and took back in one workspace, a line each.
pub async fn watch_held(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    ops: &dyn PoolOps,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
) -> Result<Vec<String>, Error> {
    flush_untold(db, key, notify, memory).await;
    let (window, held) = {
        let db = locked(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        settle(&db, key, now)?;
        let minutes = stored_int(&db, key, IDLE_HELD_SETTING, IDLE_HELD_MINUTES)?.max(1);
        let window = f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0;
        let mut held: Vec<(ReviewRequest, Option<String>)> = Vec::new();
        for r in open_requests(&db, key)? {
            if r.state != RequestState::Assigned {
                continue;
            }
            let Some(reviewer) = r.reviewer.as_deref() else {
                continue;
            };
            let pane = read_session(&db, key, reviewer)?.and_then(|s| s.pane);
            held.push((r, pane));
        }
        (window, held)
    };
    let mut out = Vec::new();
    let held_ids: HashSet<i64> = held.iter().map(|(r, _)| r.id).collect();
    for (request, pane) in held {
        let idle = match &pane {
            Some(pane) => match ops.status(pane).await {
                Ok(Some(p)) => p.session.is_some() && p.status.as_deref() == Some("idle"),
                // An unanswered or missing pane says nothing about the reviewer: the pool's own tick judges it.
                Ok(None) | Err(_) => false,
            },
            None => false,
        };
        if !idle {
            memory.idle_since.remove(&request.id);
            continue;
        }
        let since = *memory.idle_since.entry(request.id).or_insert(now);
        if now - since < window {
            continue;
        }
        let reviewer = request.reviewer.clone().unwrap_or_default();
        let what = describe_request(&request);
        match request.nudged_ts {
            None => {
                let body = nudge_body(&request, minutes(now - since));
                let notice = Notice {
                    tag: &request.slug,
                    subject: &format!("review held: {what}"),
                    from: OVERLORD,
                    body: &body,
                };
                match tell(notify, &reviewer, &notice).await {
                    Ok(()) => {
                        mark_nudged(&locked(db), request.id, &reviewer, now)?;
                        out.push(format!("{reviewer}: nudged for {what}"));
                    }
                    Err(e) => tracing::info!(
                        "reviewers {key}: nudge {reviewer} for {what}: {}",
                        e.message()
                    ),
                }
            }
            Some(nudged) if now - nudged >= window => {
                let why = format!(
                    "{reviewer} stayed idle on it with no verdict {} min after its nudge",
                    minutes(now - nudged)
                );
                let taken = take_back_silent(&locked(db), key, &request, now, &why)?;
                memory.idle_since.remove(&request.id);
                if taken != SilentTakeBack::Moved {
                    out.push(format!("{reviewer}: {what} taken back, no verdict"));
                }
                if taken == SilentTakeBack::First {
                    memory.untold.push(UntoldTakeBack {
                        key: key.to_owned(),
                        what,
                        reviewer,
                        why,
                    });
                    flush_untold(db, key, notify, memory).await;
                }
            }
            Some(_) => {}
        }
    }
    memory.idle_since.retain(|id, _| held_ids.contains(id));
    Ok(out)
}

fn nudge_body(request: &ReviewRequest, idle_minutes: i64) -> String {
    format!(
        "You hold the review of {} and have recorded no verdict for {idle_minutes} min. Record it now with your tool \
         `review_verdict`: `repo` `{}`, `pr` {}, `sha` `{}`, and `approve: true` with `note` what you checked, or \
         `changes: true` with `note` the findings. A run of yours still in flight: wait on it (`wait`) rather than \
         end your turn, since a turn that ends without a verdict reads idle. A review still unanswered after the same \
         time again goes to another reviewer.",
        describe_request(request),
        request.repo.as_deref().unwrap_or(""),
        request.pr.unwrap_or(0),
        request.sha.as_deref().unwrap_or(""),
    )
}

/// A take-back the main session was not told of yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntoldTakeBack {
    pub key: String,
    pub what: String,
    pub reviewer: String,
    pub why: String,
}

/// Tell the main session of each take-back of workspace `key` still untold; one whose send fails stays for the next
/// pass, so the main session is told once the send works and never twice.
async fn flush_untold(db: &Mutex<Db>, key: &str, notify: &dyn Notify, memory: &mut PoolMemory) {
    let mut kept = Vec::new();
    for t in std::mem::take(&mut memory.untold) {
        if t.key != key {
            kept.push(t);
            continue;
        }
        let body = format!(
            "{} held the review of {} idle with no verdict: {}. The review is back at the head of the queue, and {} is \
             passed over for it while another reviewer is live. Look at {}'s session if it keeps ending its turn \
             without a verdict.",
            t.reviewer, t.what, t.why, t.reviewer, t.reviewer
        );
        let notice = Notice {
            tag: "reviewers",
            subject: &format!("review taken back from {}: {}", t.reviewer, t.what),
            from: OVERLORD,
            body: &body,
        };
        if let Err(e) = tell_main(notify, db, key, &notice).await {
            tracing::info!(
                "reviewers {key}: tell the main session of {}: {}",
                t.what,
                e.message()
            );
            kept.push(t);
        }
    }
    memory.untold = kept;
}
