//! The review rule: checks a reviewer holding a pool review is not stale, nudges it, then opens a card and takes the
//! review back. Owned by slice G2.
//!
//! Every `idleness.review-check-minutes`, each assigned request its reviewer holds first is checked. The reviewer is
//! stale when its session reads idle, or has made no tool call since the previous check. A stale reviewer gets a nudge,
//! counted on the review card (`pool-review-done`, opened on the reviewed ticket); after `idleness.review-nudges` of
//! them the next stale check is a broken-agent card on the reviewer's ticket, or a notice to the main session when the
//! reviewer holds none, and the review goes back to the queue. A `wait-agent-review-done` reviewer is a named session
//! with its own ticket, which the end-of-turn gate covers: only pool requests are checked here.
//!
//! The check is per review card: a ticket with several pull requests under review has one card, its requests are
//! checked together, and the card counts the nudges while any of their reviewers is stale. The check time is the card's
//! `next_ts`, so a restart neither skips a check nor repeats one; a nudge that reached nobody is retried the next pass.
//!
//! A request whose ticket has no review card (it waits on `pr-merged`, as a ready slot's ticket does, or on nothing) has
//! no nudge count: once its reviewer has been quiet (idle, or no tool call) `idleness.review-stuck-minutes` since it
//! began the review or since its last tool call, the review is taken back, that reviewer passed over, the review handed
//! to another idle reviewer at once, and the main session told who held it and who has it now.

use std::collections::BTreeMap;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{
    REVIEW_CHECK_MINUTES, REVIEW_CHECK_SETTING, REVIEW_NUDGES, REVIEW_NUDGES_SETTING,
    REVIEW_STUCK_MINUTES, REVIEW_STUCK_SETTING,
};
use crate::idleness::records::open_broken;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::reviewer::dispatch::dispatch_reviews;
use crate::reviewer::held::UntoldTakeBack;
use crate::reviewer::pool::{PoolMemory, PoolOps};
use crate::reviewer::requests::{
    RequestKind, RequestState, ReviewRequest, SilentTakeBack, describe_request, first_held,
    mark_nudged, open_requests, request_by_id, take_back_silent,
};
use crate::session_files::tools::tool_calls;
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::stored::stored_int;
use crate::store::tickets::open_of_session;

/// The name of the card a pool review opens on the reviewed ticket (`idleness::cases::Case::PoolReviewDone`).
const REVIEW_CARD: &str = "pool-review-done";
/// The cause of the broken-agent card a reviewer that stayed stale gets.
const STALE_CAUSE: &str = "review-stale";

/// What a check decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewStep {
    Fine,
    Nudge,
    Broken,
}

/// Pure: stale = idle at the check, or no tool call since the previous check. A stale reviewer is nudged while it has
/// had fewer than `max_nudges`, then the review is broken.
pub fn review_step(stale: bool, nudges: i64, max_nudges: i64) -> ReviewStep {
    if !stale {
        ReviewStep::Fine
    } else if nudges < max_nudges {
        ReviewStep::Nudge
    } else {
        ReviewStep::Broken
    }
}

/// The newest tool call (its start or its answer) in the session file at `path`; none when it has made none.
fn last_tool_call(path: &str) -> Option<f64> {
    tool_calls(std::path::Path::new(path))
        .iter()
        .flat_map(|c| [Some(c.started), c.result.as_ref().map(|r| r.ts)])
        .flatten()
        .reduce(f64::max)
}

/// What a reviewer's pane shows: its status word and its session file.
struct Reading {
    status: String,
    session_file: Option<String>,
}

async fn read_pane(ops: &dyn PoolOps, pane: &str) -> Option<Reading> {
    let p = ops.status(pane).await.ok().flatten()?;
    p.session.as_ref()?;
    Some(Reading {
        status: p.status.clone()?,
        session_file: p.env_session.and_then(|s| s.value),
    })
}

fn nudge_body(request: &ReviewRequest) -> String {
    if request.kind == RequestKind::Condition {
        return format!(
            "Review {} is waiting on you. Record your verdict now with your tool `review_condition`: `name` `{}`, and \
             `accept: true`, or `reject: true` with `reasons` the proposer can act on. Post from what you have read: a \
             run or sub-agent of yours still in flight, wait on it (`wait`) or kill it (`proc://<name>/kill`), rather \
             than end your turn without a verdict. A review still unanswered after a few more reminders goes to \
             another reviewer.",
            describe_request(request),
            request.probe.as_deref().unwrap_or(&request.slug),
        );
    }
    format!(
        "Review {} is waiting on you. Record your verdict now with your tool `review_verdict`: `repo` `{}`, `pr` {}, \
         `sha` `{}`, and `approve: true` with `note` what you checked, or `changes: true` with `note` the findings. \
         Post from what you have read: a run or sub-agent of yours still in flight, wait on it (`wait`) or kill it \
         (`proc://<name>/kill`), rather than end your turn without a verdict; re-reading the same head never changes \
         it. A review still unanswered after a few more reminders goes to another reviewer.",
        describe_request(request),
        request.repo.as_deref().unwrap_or(""),
        request.pr.unwrap_or(0),
        request.sha.as_deref().unwrap_or(""),
    )
}

/// The review card of `request`'s ticket, when W opened one.
fn card_of(db: &Db, key: &str, request: &ReviewRequest) -> Result<Option<BlockerRow>, Error> {
    Ok(blockers::open_of(db, key, &request.slug)?
        .into_iter()
        .find(|c| c.kind == BlockerKind::Wait && c.name == REVIEW_CARD))
}

/// The rule over `key`'s assigned pool requests at `now`; a line per nudge and per take-back.
pub async fn review_rule(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    ops: &dyn PoolOps,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
) -> Result<Vec<String>, Error> {
    let (interval, max_nudges, stuck_after, requests) = {
        let db = lock(db);
        let minutes = stored_int(&db, key, REVIEW_CHECK_SETTING, REVIEW_CHECK_MINUTES)?.max(1);
        let max = stored_int(&db, key, REVIEW_NUDGES_SETTING, REVIEW_NUDGES)?.max(0);
        let stuck = stored_int(&db, key, REVIEW_STUCK_SETTING, REVIEW_STUCK_MINUTES)?.max(1);
        let mut held = Vec::new();
        for request in open_requests(&db, key)? {
            let Some(reviewer) = request.reviewer.clone() else {
                continue;
            };
            if request.state != RequestState::Assigned {
                continue;
            }
            // Only the request a reviewer holds first is judged: a pinned one behind it is not begun.
            let Some(began) = first_held(&db, key, &reviewer)?
                .filter(|(first, _)| first.id == request.id)
                .map(|(_, since)| since)
            else {
                continue;
            };
            let pane =
                crate::store::sessions::read_session(&db, key, &reviewer)?.and_then(|s| s.pane);
            let card = card_of(&db, key, &request)?;
            held.push((
                Held {
                    request,
                    reviewer,
                    pane,
                    began,
                },
                card,
            ));
        }
        (
            minutes_to_seconds(minutes),
            max,
            minutes_to_seconds(stuck),
            held,
        )
    };
    // One card per reviewed ticket: its requests (one per pull request) are checked together, on its cadence and its
    // count.
    let mut by_card: BTreeMap<i64, (BlockerRow, Vec<Held>)> = BTreeMap::new();
    let mut uncarded = Vec::new();
    for (held, card) in requests {
        // Nothing counts nudges without the card the review opened on its ticket: the stuck check covers those.
        let Some(card) = card else {
            uncarded.push(held);
            continue;
        };
        by_card
            .entry(card.id)
            .or_insert_with(|| (card, Vec::new()))
            .1
            .push(held);
    }
    let mut out = Vec::new();
    for h in uncarded {
        if let Some(why) = stuck_why(ops, &h, now, stuck_after).await {
            out.extend(release_stuck(db, key, now, notify, memory, &h, why).await?);
        }
    }
    for (card, held) in by_card.into_values() {
        let since_of =
            |r: &ReviewRequest| r.assigned_ts.unwrap_or(card.raised_ts).max(card.raised_ts);
        let first = held
            .iter()
            .map(|h| since_of(&h.request))
            .reduce(f64::min)
            .unwrap_or(card.raised_ts);
        let due = card.next_ts.unwrap_or(first + interval);
        if now < due {
            continue;
        }
        let mut read_any = false;
        let mut stale = Vec::new();
        for h in held {
            let Some(pane) = h.pane.as_deref() else {
                continue;
            };
            let Some(reading) = read_pane(ops, pane).await else {
                continue;
            };
            read_any = true;
            let previous = (due - interval).max(since_of(&h.request));
            let quiet = match reading.status.as_str() {
                "idle" => true,
                "working" => reading
                    .session_file
                    .as_deref()
                    .is_some_and(|path| last_tool_call(path).is_none_or(|t| t <= previous)),
                _ => false,
            };
            if quiet {
                stale.push(h);
            }
        }
        // Nothing known of any reviewer: the next pass looks again.
        if !read_any {
            continue;
        }
        match review_step(!stale.is_empty(), card.nudges, max_nudges) {
            ReviewStep::Fine => {
                let db = lock(db);
                blockers::set_next(&db, key, card.id, Some(now + interval))?;
                if card.nudges > 0 {
                    blockers::set_nudges(&db, key, card.id, 0)?;
                }
            }
            ReviewStep::Nudge => {
                let mut sent = false;
                for h in &stale {
                    let what = describe_request(&h.request);
                    let notice = Notice {
                        tag: &h.request.slug,
                        subject: &format!("review held: {what}"),
                        from: OVERLORD,
                        body: &nudge_body(&h.request),
                    };
                    match tell(notify, &h.reviewer, &notice).await {
                        Ok(()) => {
                            mark_nudged(&lock(db), h.request.id, &h.reviewer, now)?;
                            out.push(format!("{}: nudged for {what}", h.reviewer));
                            sent = true;
                        }
                        Err(e) => tracing::info!(
                            "reviewers {key}: nudge {} for {what}: {}",
                            h.reviewer,
                            e.message()
                        ),
                    }
                }
                // A nudge that reached nobody counts for nothing: the next pass tries again.
                if sent {
                    let db = lock(db);
                    blockers::set_nudges(&db, key, card.id, card.nudges + 1)?;
                    blockers::set_next(&db, key, card.id, Some(now + interval))?;
                }
            }
            ReviewStep::Broken => {
                for h in stale {
                    out.extend(break_review(db, key, now, notify, memory, &h, card.nudges).await?);
                }
                let db = lock(db);
                blockers::set_nudges(&db, key, card.id, 0)?;
                blockers::set_next(&db, key, card.id, None)?;
            }
        }
    }
    Ok(out)
}

/// One assigned request as the rule reads it: the request, its reviewer and the reviewer's pane.
struct Held {
    request: ReviewRequest,
    reviewer: String,
    pane: Option<String>,
    /// When its reviewer could begin on it (`first_held`).
    began: f64,
}

fn minutes_to_seconds(minutes: i64) -> f64 {
    f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0
}

/// Why `h`'s reviewer is stuck on it: quiet (idle, or working with no tool call) `stuck_after` seconds since it began
/// the review or since its last tool call, whichever is later. None while it is not, or its pane cannot be read.
async fn stuck_why(ops: &dyn PoolOps, h: &Held, now: f64, stuck_after: f64) -> Option<String> {
    if now - h.began < stuck_after {
        return None;
    }
    let reading = read_pane(ops, h.pane.as_deref()?).await?;
    if !matches!(reading.status.as_str(), "idle" | "working") {
        return None;
    }
    let last = reading
        .session_file
        .as_deref()
        .and_then(last_tool_call)
        .map_or(h.began, |t| t.max(h.began));
    let quiet = now - last;
    (quiet >= stuck_after).then(|| {
        format!(
            "{} was {} {:.0} min with no tool call and no verdict",
            h.reviewer,
            reading.status,
            (quiet / 60.0).floor()
        )
    })
}

/// Take `h`'s stuck review back (`why`): its reviewer passed over, the review handed out again at once, and the main
/// session told who held it and who has it now. Its line, unless the request moved on (a verdict, another reviewer)
/// since it was read.
async fn release_stuck(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
    h: &Held,
    why: String,
) -> Result<Option<String>, Error> {
    let reviewer = &h.reviewer;
    let what = describe_request(&h.request);
    let taken = take_back_silent(&lock(db), key, &h.request, now, &why)?;
    if taken == SilentTakeBack::Moved {
        return Ok(None);
    }
    if let Err(e) = dispatch_reviews(db, key, notify, now).await {
        tracing::info!(
            "reviewers {key}: hand out {what} after its take-back: {}",
            e.message()
        );
    }
    let handed_to = request_by_id(&lock(db), h.request.id)?
        .filter(|r| r.state == RequestState::Assigned)
        .and_then(|r| r.reviewer);
    let line = format!(
        "{reviewer}: {what} taken back, stuck, {}",
        handed_to.as_deref().map_or_else(
            || "waiting for a reviewer".to_owned(),
            |n| format!("handed to {n}")
        )
    );
    memory.untold.push(UntoldTakeBack {
        key: key.to_owned(),
        what,
        reviewer: reviewer.clone(),
        why,
        handed_to,
    });
    crate::reviewer::held::flush_untold(db, key, notify, memory).await;
    Ok(Some(line))
}

/// Take `h`'s review back from its reviewer, stale after `nudges` nudges; only once it was taken back, a broken-agent
/// card on the reviewer's head ticket, or the main session told when it holds none. Its line, unless the request had
/// moved on (a verdict, another reviewer) since it was read.
async fn break_review(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
    h: &Held,
    nudges: i64,
) -> Result<Option<String>, Error> {
    let reviewer = &h.reviewer;
    let what = describe_request(&h.request);
    let why = format!("{reviewer} stayed stale on it with no verdict after {nudges} nudges");
    let (taken, carded) = {
        let db = lock(db);
        let taken = take_back_silent(&db, key, &h.request, now, &why)?;
        if taken == SilentTakeBack::Moved {
            return Ok(None);
        }
        let head = open_of_session(&db, key, reviewer)?.into_iter().next();
        if let Some(head) = &head {
            open_broken(
                &db,
                key,
                &head.slug,
                BlockerKind::BrokenAgent,
                STALE_CAUSE,
                &format!("{reviewer} held the review of {what} and recorded no verdict"),
                Some(&why),
                now,
            )?;
        }
        (taken, head.is_some())
    };
    let line = format!("{reviewer}: {what} taken back, no verdict");
    if taken == SilentTakeBack::First && !carded {
        memory.untold.push(UntoldTakeBack {
            key: key.to_owned(),
            what,
            reviewer: reviewer.clone(),
            why,
            handed_to: None,
        });
        crate::reviewer::held::flush_untold(db, key, notify, memory).await;
    }
    Ok(Some(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_reviewer_is_fine_a_stale_one_is_nudged_then_broken() {
        assert_eq!(review_step(false, 0, 3), ReviewStep::Fine);
        assert_eq!(review_step(false, 3, 3), ReviewStep::Fine);
        assert_eq!(review_step(true, 0, 3), ReviewStep::Nudge);
        assert_eq!(review_step(true, 2, 3), ReviewStep::Nudge);
        assert_eq!(review_step(true, 3, 3), ReviewStep::Broken);
        assert_eq!(review_step(true, 0, 0), ReviewStep::Broken);
    }
}
