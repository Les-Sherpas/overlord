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
use std::sync::Mutex;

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
use crate::locks::lock;
use crate::merge::slots::minutes;
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::store::sessions::read_session;
use crate::store::stored::stored_int;
use crate::store::workspaces::is_stopped;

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
    let Some(Held {
        idle_window,
        working_window,
        requests,
    }) = load_held(&lock(db), key, now)?
    else {
        return Ok(Vec::new());
    };
    let pass = HeldPass {
        db,
        key,
        now,
        notify,
    };
    let mut out = Vec::new();
    let held_ids: HashSet<i64> = requests.iter().map(|h| h.request.id).collect();
    for HeldRequest {
        request,
        pane,
        first,
    } in requests
    {
        let clock = (key.to_owned(), request.id);
        let line = match pane_status(ops, pane.as_deref()).await.as_deref() {
            Some("idle") => {
                memory.working_since.remove(&clock);
                let since = *memory.idle_since.entry(clock).or_insert(now);
                pass.idle_on_held(memory, idle_window, &request, since)
                    .await?
            }
            Some("working") if first => {
                memory.idle_since.remove(&clock);
                let sighted = *memory.working_since.entry(clock).or_insert(now);
                pass.work_on_held(memory, working_window, &request, sighted)
                    .await?
            }
            _ => {
                memory.idle_since.remove(&clock);
                memory.working_since.remove(&clock);
                None
            }
        };
        out.extend(line);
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

/// One workspace's assigned requests and the two windows they are judged on.
struct Held {
    idle_window: f64,
    working_window: f64,
    requests: Vec<HeldRequest>,
}

/// An assigned request, its reviewer's pane, and whether it is the request that reviewer holds first.
struct HeldRequest {
    request: ReviewRequest,
    pane: Option<String>,
    first: bool,
}

/// The workspace's assigned requests after [`settle`]; `None` while the workspace is stopped.
fn load_held(db: &Db, key: &str, now: f64) -> Result<Option<Held>, Error> {
    if is_stopped(db, key)? {
        return Ok(None);
    }
    settle(db, key, now)?;
    let window = |setting, default| -> Result<f64, Error> {
        let minutes = stored_int(db, key, setting, default)?.max(1);
        Ok(f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0)
    };
    let idle_window = window(IDLE_HELD_SETTING, IDLE_HELD_MINUTES)?;
    let working_window = window(WORKING_HELD_SETTING, WORKING_HELD_MINUTES)?;
    let mut requests = Vec::new();
    for request in open_requests(db, key)? {
        if request.state != RequestState::Assigned {
            continue;
        }
        let Some(reviewer) = request.reviewer.as_deref() else {
            continue;
        };
        let pane = read_session(db, key, reviewer)?.and_then(|s| s.pane);
        // Only the request the reviewer holds first is judged while it works: a request pinned to a busy reviewer is
        // assigned at once but not begun, so its clock would be a lie.
        let first = first_held(db, key, reviewer)?.is_some_and(|(first, _)| first.id == request.id);
        requests.push(HeldRequest {
            request,
            pane,
            first,
        });
    }
    Ok(Some(Held {
        idle_window,
        working_window,
        requests,
    }))
}

/// The status the reviewer's pane reads; none when it has no pane, the pane is not this session's (between agents),
/// or the pane is missing or unanswered: nothing is known of the reviewer then, and the pool's own tick judges it.
async fn pane_status(ops: &dyn PoolOps, pane: Option<&str>) -> Option<String> {
    match ops.status(pane?).await {
        Ok(Some(p)) => p.session.as_ref().and(p.status.clone()),
        Ok(None) | Err(_) => None,
    }
}

/// Which of the two clocks a take-back retires.
#[derive(Clone, Copy)]
enum Clock {
    Idle,
    Working,
}

/// One workspace's pass over its held requests.
struct HeldPass<'a> {
    db: &'a Mutex<Db>,
    key: &'a str,
    now: f64,
    notify: &'a dyn Notify,
}

impl HeldPass<'_> {
    /// An idle reviewer: nudged once `window` after the pass first saw it idle (`since`), and the review taken back a
    /// window after that nudge.
    async fn idle_on_held(
        &self,
        memory: &mut PoolMemory,
        window: f64,
        request: &ReviewRequest,
        since: f64,
    ) -> Result<Option<String>, Error> {
        let now = self.now;
        if now - since < window {
            return Ok(None);
        }
        match request.nudged_ts {
            None => {
                self.nudge(request, &nudge_body(request, minutes(now - since)))
                    .await
            }
            Some(nudged) if now - nudged >= window => {
                let why = format!(
                    "{} stayed idle on it with no verdict {} min after its nudge",
                    reviewer_of(request),
                    minutes(now - nudged)
                );
                self.take_back(memory, request, why, Clock::Idle).await
            }
            Some(_) => Ok(None),
        }
    }

    /// The same two steps for a reviewer whose pane reads *working* on the request it holds first: nudged once
    /// `window` after the pass first saw it at work (`sighted`, in [`PoolMemory`], the idle clock's twin), and the
    /// review taken back a window after that nudge. Both windows must have passed, so a reviewer already nudged while
    /// idle is not replaced the moment it is next seen working.
    async fn work_on_held(
        &self,
        memory: &mut PoolMemory,
        window: f64,
        request: &ReviewRequest,
        sighted: f64,
    ) -> Result<Option<String>, Error> {
        let now = self.now;
        if now - sighted < window {
            return Ok(None);
        }
        let Some(nudged) = request.nudged_ts else {
            return self
                .nudge(request, &work_nudge_body(request, minutes(now - sighted)))
                .await;
        };
        if now - nudged < window {
            return Ok(None);
        }
        let why = format!(
            "{} stayed at work on it with no verdict {} min after its nudge",
            reviewer_of(request),
            minutes(now - nudged)
        );
        self.take_back(memory, request, why, Clock::Working).await
    }

    /// Tell the reviewer `body` and mark the request nudged; its line, or none when the send failed (logged, so the
    /// next pass nudges again).
    async fn nudge(&self, request: &ReviewRequest, body: &str) -> Result<Option<String>, Error> {
        let reviewer = reviewer_of(request);
        let what = describe_request(request);
        let notice = Notice {
            tag: &request.slug,
            subject: &format!("review held: {what}"),
            from: OVERLORD,
            body,
        };
        match tell(self.notify, &reviewer, &notice).await {
            Ok(()) => {
                mark_nudged(&lock(self.db), request.id, &reviewer, self.now)?;
                Ok(Some(format!("{reviewer}: nudged for {what}")))
            }
            Err(e) => {
                tracing::info!(
                    "reviewers {}: nudge {reviewer} for {what}: {}",
                    self.key,
                    e.message()
                );
                Ok(None)
            }
        }
    }

    /// Take the review back for `why` and retire its `clock`; its line unless the request had moved on, and the main
    /// session told of a first take-back.
    async fn take_back(
        &self,
        memory: &mut PoolMemory,
        request: &ReviewRequest,
        why: String,
        clock: Clock,
    ) -> Result<Option<String>, Error> {
        let key = self.key;
        let taken = take_back_silent(&lock(self.db), key, request, self.now, &why)?;
        // The clock is per assignment: the take-back dispatch hands the same request id to another reviewer, which
        // must start its own window rather than inherit the wedge of the one it replaced.
        let clocks = match clock {
            Clock::Idle => &mut memory.idle_since,
            Clock::Working => &mut memory.working_since,
        };
        clocks.remove(&(key.to_owned(), request.id));
        let reviewer = reviewer_of(request);
        let what = describe_request(request);
        let line = (taken != SilentTakeBack::Moved)
            .then(|| format!("{reviewer}: {what} taken back, no verdict"));
        if taken == SilentTakeBack::First {
            memory.untold.push(UntoldTakeBack {
                key: key.to_owned(),
                what,
                reviewer,
                why,
            });
            flush_untold(self.db, key, self.notify, memory).await;
        }
        Ok(line)
    }
}

fn reviewer_of(request: &ReviewRequest) -> String {
    request.reviewer.clone().unwrap_or_default()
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
