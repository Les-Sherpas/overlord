//! A reviewer that holds a review and goes quiet. [`watch_held`] runs the review rule
//! ([`crate::idleness::review::review_rule`]) over the pool's assigned requests and settles a verdict first
//! ([`settle`]), so a verdict closes the request before any check. The rule nudges a stale reviewer, then opens a card
//! and takes the review back; a take-back the main session was not told of waits in [`PoolMemory`] until it is.

use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use super::pool::{PoolMemory, PoolOps};
use super::requests::settle;
use crate::idleness::review::review_rule;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell_main};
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
    {
        let db = lock(db);
        if is_stopped(&db, key)? {
            return Ok(Vec::new());
        }
        settle(&db, key, now)?;
    }
    review_rule(db, key, now, ops, notify, memory).await
}

/// A take-back the main session was not told of yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntoldTakeBack {
    pub key: String,
    pub what: String,
    pub reviewer: String,
    pub why: String,
    /// The reviewer it was handed to at once; none while it waits at the head of the queue.
    pub handed_to: Option<String>,
}

/// Tell the main session of each take-back of workspace `key` still untold; one whose send fails stays for the next
/// pass, so the main session is told once the send works and never twice.
pub(crate) async fn flush_untold(
    db: &Mutex<Db>,
    key: &str,
    notify: &dyn Notify,
    memory: &mut PoolMemory,
) {
    let mut kept = Vec::new();
    for t in std::mem::take(&mut memory.untold) {
        if t.key != key {
            kept.push(t);
            continue;
        }
        let now_where = match &t.handed_to {
            Some(next) if *next == t.reviewer => {
                format!("No other reviewer is live, so the review is handed back to {next}")
            }
            Some(next) => format!(
                "The review is handed to {next}, and {} is passed over for it; a verdict {} sends on it now is refused",
                t.reviewer, t.reviewer
            ),
            None => format!(
                "The review is back at the head of the queue, and {} is passed over for it while another reviewer is \
                 live",
                t.reviewer
            ),
        };
        let body = format!(
            "{} held the review of {} with no verdict: {}. {now_where}. Look at {}'s session if it keeps ending its \
             turn without a verdict.",
            t.reviewer, t.what, t.why, t.reviewer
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
