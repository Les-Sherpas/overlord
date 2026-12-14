//! A reviewer that holds a review and says nothing. A reviewer whose turn ended (idle, its child running) with no
//! verdict on its request's head for `reviewers.idle-held-minutes` is nudged once to record it; after the same time
//! again with still no verdict the request is taken back, the reviewer is passed over for it, and the main session is
//! told once per request. A verdict closes the request first ([`settle`]), so it settles every step.
//!
//! A reviewer that reads *working* is judged on the same two steps, on `reviewers.working-held-minutes`: it is nudged
//! once past that time on the review it holds first, and the review is taken back a window after the nudge. Nothing
//! else recovers it — the supervisor's stagnation pass only reports one that works too long
//! (`supervisor::stagnation`), and the pane of a reviewer stuck re-running a check never reads idle.
//!
//! Both clocks live in [`PoolMemory`] — shared by every workspace's pass, so each is keyed by the workspace and the
//! request id, and a pass retires only its own — and start when a pass first sees the reviewer in that state on its
//! request, so a reviewer that turns from idle to working restarts the idle one. Only the nudge is stored on the
//! request (`nudged_ts`), so a restart never nudges twice; the sighting clock is lost with the daemon, which costs a
//! window at worst, never a wrong take-back.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::Error;
use overlord_db::Db;

use super::pool::{PoolMemory, PoolOps};
use super::requests::{
    RequestState, ReviewRequest, SilentTakeBack, describe_request, first_held, mark_nudged,
    open_requests, settle, take_back_silent,
};
use crate::config::stored::{
    IDLE_HELD_MINUTES, IDLE_HELD_SETTING, WORKING_HELD_MINUTES, WORKING_HELD_SETTING,
};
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
    let (idle_window, working_window, held) = {
        let db = locked(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        settle(&db, key, now)?;
        let idle_minutes = stored_int(&db, key, IDLE_HELD_SETTING, IDLE_HELD_MINUTES)?.max(1);
        let idle_window = f64::from(i32::try_from(idle_minutes).unwrap_or(i32::MAX)) * 60.0;
        let working_minutes =
            stored_int(&db, key, WORKING_HELD_SETTING, WORKING_HELD_MINUTES)?.max(1);
        let working_window = f64::from(i32::try_from(working_minutes).unwrap_or(i32::MAX)) * 60.0;
        let mut held: Vec<(ReviewRequest, Option<String>, bool)> = Vec::new();
        for r in open_requests(&db, key)? {
            if r.state != RequestState::Assigned {
                continue;
            }
            let Some(reviewer) = r.reviewer.as_deref() else {
                continue;
            };
            let pane = read_session(&db, key, reviewer)?.and_then(|s| s.pane);
            // Only the request the reviewer holds first is judged while it works: a request pinned to a busy reviewer
            // is assigned at once but not begun, so its clock would be a lie.
            let first = first_held(&db, key, reviewer)?.is_some_and(|(first, _)| first.id == r.id);
            held.push((r, pane, first));
        }
        (idle_window, working_window, held)
    };
    let mut out = Vec::new();
    let held_ids: HashSet<i64> = held.iter().map(|(r, _, _)| r.id).collect();
    for (request, pane, first) in held {
        let state = match &pane {
            Some(pane) => match ops.status(pane).await {
                // Not this session's pane (between agents): nothing is known of the reviewer.
                Ok(Some(p)) => p.session.as_ref().and(p.status.clone()),
                // An unanswered or missing pane says nothing about the reviewer: the pool's own tick judges it.
                Ok(None) | Err(_) => None,
            },
            None => None,
        };
        if state.as_deref() != Some("idle") {
            memory.idle_since.remove(&(key.to_owned(), request.id));
            if state.as_deref() == Some("working") && first {
                let sighted = *memory
                    .working_since
                    .entry((key.to_owned(), request.id))
                    .or_insert(now);
                work_on_held(
                    db,
                    key,
                    now,
                    notify,
                    memory,
                    working_window,
                    &request,
                    sighted,
                    &mut out,
                )
                .await?;
            } else {
                memory.working_since.remove(&(key.to_owned(), request.id));
            }
            continue;
        }
        memory.working_since.remove(&(key.to_owned(), request.id));
        let since = *memory
            .idle_since
            .entry((key.to_owned(), request.id))
            .or_insert(now);
        if now - since < idle_window {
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
            Some(nudged) if now - nudged >= idle_window => {
                let why = format!(
                    "{reviewer} stayed idle on it with no verdict {} min after its nudge",
                    minutes(now - nudged)
                );
                let taken = take_back_silent(&locked(db), key, &request, now, &why)?;
                memory.idle_since.remove(&(key.to_owned(), request.id));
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
    // Retire only this workspace's clocks: `PoolMemory` is shared by every workspace's pass, so an id-only retain
    // would drop every other workspace's clocks each round and no sighting would ever reach its window.
    memory
        .idle_since
        .retain(|(k, id), _| k != key || held_ids.contains(id));
    memory
        .working_since
        .retain(|(k, id), _| k != key || held_ids.contains(id));
    Ok(out)
}

/// The same two steps for a reviewer whose pane reads *working* on the request it holds first: nudged once `window`
/// after the pass first saw it at work (`sighted`, in [`PoolMemory`], the idle clock's twin), and the review taken
/// back a window after that nudge. Both windows must have passed, so a reviewer already nudged while idle is not
/// replaced the moment it is next seen working.
#[allow(clippy::too_many_arguments)]
async fn work_on_held(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
    window: f64,
    request: &ReviewRequest,
    sighted: f64,
    out: &mut Vec<String>,
) -> Result<(), Error> {
    if now - sighted < window {
        return Ok(());
    }
    let reviewer = request.reviewer.clone().unwrap_or_default();
    let what = describe_request(request);
    let Some(nudged) = request.nudged_ts else {
        let body = work_nudge_body(request, minutes(now - sighted));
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
        return Ok(());
    };
    if now - nudged < window {
        return Ok(());
    }
    let why = format!(
        "{reviewer} stayed at work on it with no verdict {} min after its nudge",
        minutes(now - nudged)
    );
    let taken = take_back_silent(&locked(db), key, request, now, &why)?;
    // The clock is per assignment, like the idle one: the take-back dispatch hands the same request id to another
    // reviewer, which must start its own window rather than inherit the wedge of the one it replaced.
    memory.working_since.remove(&(key.to_owned(), request.id));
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
    Ok(())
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

/// The nudge for a reviewer that reads *working*: it must stop and record, not verify again. A `task` child that
/// stopped publishing is killed and the verdict posted from what the reviewer has already read; re-reading the same
/// head never converges and never changes a verdict it already has.
fn work_nudge_body(request: &ReviewRequest, working_minutes: i64) -> String {
    format!(
        "You have been working on the review of {} for {working_minutes} min with no verdict. Stop and record it now \
         with your tool `review_verdict`: `repo` `{}`, `pr` {}, `sha` `{}`, and `approve: true` with `note` what you \
         checked, or `changes: true` with `note` the findings. Post from what you have read: a sub-agent of yours \
         still in flight, kill it (`proc://<name>/kill`: `write` to it with empty content) and post the verdict from \
         your own reading; re-reading or re-verifying this same head never changes a verdict you already hold. A review \
         still unanswered a window from now goes to another reviewer.",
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
            "{} held the review of {} with no verdict: {}. The review is back at the head of the queue, and {} is \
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
