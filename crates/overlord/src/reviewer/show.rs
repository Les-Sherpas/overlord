//! The reviewer pool as readers show it: each reviewer idle or reviewing (and what), then the
//! requests still waiting.

use std::cmp::Ordering;
use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

use super::requests::{
    RequestKind, RequestState, ReviewRequest, ReviewWait, describe_request, first_held,
    open_requests, review_wait, waited_minutes,
};
use crate::merge::slots::minutes;
use crate::profile::Profile;
use crate::store::sessions::standing_sessions;

/// One pool reviewer, in TS's key order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewerView {
    pub session: String,
    /// When it went idle; none while it reviews, or for a slot that never went idle through the pool.
    pub idle_since: Option<String>,
    pub model: Option<String>,
    pub pane: Option<String>,
    /// What it reviews (`owner/repo#12 abc1234`); none while idle.
    pub reviewing: Option<String>,
    /// Whole minutes it has held that review without a verdict; none while idle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_minutes: Option<i64>,
    pub slot: String,
    /// `idle` or `reviewing`.
    pub state: &'static str,
    pub home: Option<String>,
}

/// One request not handed out yet, in TS's key order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitingView {
    pub id: i64,
    pub kind: &'static str,
    /// The reviewer it waits for, when its row's owner named one.
    pub pinned: Option<String>,
    /// Whole minutes it has waited for a reviewer since its head turned green; none while it waits on its checks.
    pub reviewer_minutes: Option<i64>,
    pub since: Option<String>,
    /// Whole minutes since it was asked (or went back to the queue), checks included.
    pub waited_minutes: i64,
    /// What holds it ([`ReviewWait::word`]): `reviewer` for an idle one, else its head's checks (`checks-running`,
    /// `checks-red`, `checks-unread`), which no idle reviewer can unblock.
    pub waits_on: &'static str,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoolView {
    pub reviewers: Vec<ReviewerView>,
    pub waiting: Vec<WaitingView>,
}

fn kind_word(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Merge => "merge",
        RequestKind::Condition => "condition",
    }
}

/// JS `Number(a) - Number(b)` as a sort comparator: a slot that is no number keeps its place.
fn by_slot(a: Option<&str>, b: Option<&str>) -> Ordering {
    let num = |s: Option<&str>| s.unwrap_or("").trim().parse::<f64>().unwrap_or(f64::NAN);
    num(a).partial_cmp(&num(b)).unwrap_or(Ordering::Equal)
}

/// The pool in slot order and its FIFO; `overlord reviewer show` and `overlord status` read it.
pub fn pool_view(db: &Db, key: &str, now: f64) -> Result<PoolView, Error> {
    let open = open_requests(db, key)?;
    let idle: HashMap<String, f64> = {
        let mut stmt = db.conn().prepare(
            "SELECT name, idle_ts FROM sessions WHERE workspace=? AND profile='reviewer'",
        )?;
        stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut rows: Vec<_> = standing_sessions(db, key)?
        .into_iter()
        .filter(|a| a.profile == Some(Profile::Reviewer))
        .collect();
    rows.sort_by(|a, b| by_slot(a.instance.as_deref(), b.instance.as_deref()));
    // When each reviewer began on the review it reads first (see `first_held`).
    let mut started: HashMap<String, f64> = HashMap::new();
    for a in &rows {
        if let Some((_, since)) = first_held(db, key, &a.name)? {
            started.insert(a.name.clone(), since);
        }
    }
    let reviewers = rows
        .into_iter()
        .map(|a| {
            let held: Vec<&ReviewRequest> = open
                .iter()
                .filter(|r| {
                    r.state == RequestState::Assigned
                        && r.reviewer.as_deref() == Some(a.name.as_str())
                })
                .collect();
            ReviewerView {
                // `idle_ts` defaults to 0 for a slot that never went idle through the pool: unknown, not 1970.
                idle_since: if held.is_empty() {
                    iso(idle.get(&a.name).copied().filter(|ts| *ts != 0.0))
                } else {
                    None
                },
                model: a.model,
                pane: a.pane,
                reviewing: (!held.is_empty()).then(|| {
                    held.iter()
                        .map(|r| describe_request(r))
                        .collect::<Vec<_>>()
                        .join(", ")
                }),
                held_minutes: started.get(&a.name).map(|at| minutes((now - at).max(0.0))),
                slot: a.instance.unwrap_or_default(),
                state: if held.is_empty() { "idle" } else { "reviewing" },
                home: a.home,
                session: a.name,
            }
        })
        .collect();
    let waiting = open
        .iter()
        .filter(|r| r.state == RequestState::Waiting)
        .map(|r| {
            let wait = review_wait(db, key, r, now)?;
            Ok(WaitingView {
                id: r.id,
                kind: kind_word(r.kind),
                pinned: r.pinned.clone(),
                reviewer_minutes: match wait {
                    ReviewWait::Reviewer { minutes } => Some(minutes),
                    ReviewWait::ChecksRunning
                    | ReviewWait::ChecksRed
                    | ReviewWait::ChecksUnread => None,
                },
                since: iso(Some(r.created_ts)),
                waited_minutes: waited_minutes(r, now),
                waits_on: wait.word(),
                what: describe_request(r),
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok(PoolView { reviewers, waiting })
}
