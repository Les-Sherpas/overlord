//! How a train reads to a verb and to the panel: [`train_view`], and the `#a, #b` list notices name carriages by.

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use super::{Train, TrainState, carried_slots_of_train, stale};

/// `#972, #982, #981`.
pub fn pr_list(prs: &[i64]) -> String {
    prs.iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One train as `merge train declare|add|end` and the panel's `status.merge_trains` show it: its base and driver, its
/// state, its pull request while it has one, what it carries, whether its driver is gone (a declaration nothing will
/// finish) and, in one line, what it waits for.
pub fn train_view(db: &Db, key: &str, t: &Train, now: f64) -> Result<TrainView, Error> {
    let carries = carried_slots_of_train(db, key, t.id)?;
    let stale = stale(db, key, t, now)?;
    let waiting = match t.state {
        TrainState::Assembling if stale => format!(
            "its driver {} is gone: `merge_train_end` it (`id` {}), and what it carries goes back to the queue",
            t.driver, t.id
        ),
        TrainState::Assembling => format!("the train's pull request from {}", t.driver),
        TrainState::Live => {
            "its own slot: the driver's exact-head `merge_review` and green checks, then the merge queue".to_owned()
        }
        TrainState::Merged => "nothing: merged".to_owned(),
        TrainState::Ended => "nothing: ended".to_owned(),
    };
    Ok(TrainView {
        id: t.id,
        repo: t.repo.clone(),
        base: t.base.clone(),
        driver: t.driver.clone(),
        state: t.state,
        pr: t.train_pr,
        slot: t.slot_no,
        carries,
        created: overlord_core::state::iso(Some(t.created_ts)),
        note: t.note.clone(),
        stale,
        waiting,
    })
}

/// One train as [`train_view`] reads it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TrainView {
    pub id: i64,
    pub repo: String,
    pub base: String,
    /// The session that declared it and builds the train branch.
    pub driver: String,
    pub state: TrainState,
    /// Its pull request, once attached.
    #[schema(required = true)]
    pub pr: Option<i64>,
    /// Its own slot, once ordered.
    #[schema(required = true)]
    pub slot: Option<i64>,
    /// The slots it carries.
    pub carries: Vec<i64>,
    #[schema(required = true)]
    pub created: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
    /// Whether its driver is gone: a declaration nothing will finish.
    pub stale: bool,
    /// What it waits for, in one line.
    pub waiting: String,
}
