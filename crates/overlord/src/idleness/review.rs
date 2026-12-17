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
//! The check time is the card's `next_ts`, so a restart neither skips a check nor repeats one.

use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{
    REVIEW_CHECK_MINUTES, REVIEW_CHECK_SETTING, REVIEW_NUDGES, REVIEW_NUDGES_SETTING,
};
use crate::idleness::records::open_broken;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::reviewer::held::UntoldTakeBack;
use crate::reviewer::pool::{PoolMemory, PoolOps};
use crate::reviewer::requests::{
    RequestState, ReviewRequest, SilentTakeBack, describe_request, first_held, mark_nudged,
    open_requests, take_back_silent,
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
    let (interval, max_nudges, requests) = {
        let db = lock(db);
        let minutes = stored_int(&db, key, REVIEW_CHECK_SETTING, REVIEW_CHECK_MINUTES)?.max(1);
        let max = stored_int(&db, key, REVIEW_NUDGES_SETTING, REVIEW_NUDGES)?.max(0);
        let mut held = Vec::new();
        for request in open_requests(&db, key)? {
            let Some(reviewer) = request.reviewer.clone() else {
                continue;
            };
            if request.state != RequestState::Assigned {
                continue;
            }
            // Only the request a reviewer holds first is judged: a pinned one behind it is not begun.
            if first_held(&db, key, &reviewer)?.is_none_or(|(first, _)| first.id != request.id) {
                continue;
            }
            let pane =
                crate::store::sessions::read_session(&db, key, &reviewer)?.and_then(|s| s.pane);
            let card = card_of(&db, key, &request)?;
            held.push((request, reviewer, pane, card));
        }
        (
            f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0,
            max,
            held,
        )
    };
    let mut out = Vec::new();
    for (request, reviewer, pane, card) in requests {
        // Nothing counts nudges without the card the review opened on its ticket.
        let Some(card) = card else { continue };
        let since = request
            .assigned_ts
            .unwrap_or(card.raised_ts)
            .max(card.raised_ts);
        let due = card.next_ts.unwrap_or(since + interval);
        if now < due {
            continue;
        }
        let Some(pane) = pane else { continue };
        let Some(reading) = read_pane(ops, &pane).await else {
            continue;
        };
        let previous = (due - interval).max(since);
        let stale = match reading.status.as_str() {
            "idle" => true,
            "working" => match reading.session_file.as_deref() {
                Some(path) => last_tool_call(path).is_none_or(|t| t <= previous),
                None => false,
            },
            _ => false,
        };
        blockers::set_next(&lock(db), key, card.id, Some(now + interval))?;
        let what = describe_request(&request);
        match review_step(stale, card.nudges, max_nudges) {
            ReviewStep::Fine => {
                if card.nudges > 0 {
                    blockers::set_nudges(&lock(db), key, card.id, 0)?;
                }
            }
            ReviewStep::Nudge => {
                let notice = Notice {
                    tag: &request.slug,
                    subject: &format!("review held: {what}"),
                    from: OVERLORD,
                    body: &nudge_body(&request),
                };
                match tell(notify, &reviewer, &notice).await {
                    Ok(()) => {
                        let db = lock(db);
                        mark_nudged(&db, request.id, &reviewer, now)?;
                        blockers::set_nudges(&db, key, card.id, card.nudges + 1)?;
                        out.push(format!("{reviewer}: nudged for {what}"));
                    }
                    Err(e) => tracing::info!(
                        "reviewers {key}: nudge {reviewer} for {what}: {}",
                        e.message()
                    ),
                }
            }
            ReviewStep::Broken => {
                let why = format!(
                    "{reviewer} stayed stale on it with no verdict after {} nudges",
                    card.nudges
                );
                let taken = {
                    let db = lock(db);
                    let head = open_of_session(&db, key, &reviewer)?.into_iter().next();
                    if let Some(head) = &head {
                        open_broken(
                            &db,
                            key,
                            &head.slug,
                            BlockerKind::BrokenAgent,
                            STALE_CAUSE,
                            &format!(
                                "{reviewer} holds the review of {what} and records no verdict"
                            ),
                            Some(&why),
                            now,
                        )?;
                    }
                    let taken = take_back_silent(&db, key, &request, now, &why)?;
                    blockers::set_nudges(&db, key, card.id, 0)?;
                    blockers::set_next(&db, key, card.id, None)?;
                    (taken, head.is_some())
                };
                if taken.0 != SilentTakeBack::Moved {
                    out.push(format!("{reviewer}: {what} taken back, no verdict"));
                }
                if taken.0 == SilentTakeBack::First && !taken.1 {
                    memory.untold.push(UntoldTakeBack {
                        key: key.to_owned(),
                        what,
                        reviewer,
                        why,
                    });
                    crate::reviewer::held::flush_untold(db, key, notify, memory).await;
                }
            }
        }
    }
    Ok(out)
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
