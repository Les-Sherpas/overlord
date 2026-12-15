//! Merge slots: a session orders one as soon as it knows it will open a pull request ([`order`]), attaches the pull
//! request when it exists ([`attach`]), refreshes it and marks it ready when its gate is green ([`refresh`]), and the
//! orchestrator alone calls it ([`call`]) for a while ([`extend`] renews it, [`revoke`] takes it back). A call starts
//! overlord's land of the slot ([`super::land`]): overlordd brings its branch up to date, waits for its checks and merges
//! it through the GitHub API. No session ever merges, and the guard refuses every `gh pr merge`.
//!
//! A land that runs out is `expired`; the session's `merge update --ready` requeues the slot on its current head, keeping
//! its place in the queue. The settle pass ([`super::pass`]) follows GitHub: merged, closed, a head that moved while the
//! slot waited or landed (which sends it back to its review), a red check. [`plan`] is the order the orchestrator calls
//! slots in: called ones first, then ready (small before large), then preparing and ordered, a ready slot that shares a
//! change with an earlier ready or called one deferred behind it (see [`shared_change`]: the files both heads change once
//! read, else the declared areas; a slot with no pull request never defers one), `merge.auto-merge` being `no` and a
//! dependency that is not merged keeping a slot out of the order.
//!
//! The review gate lives here too ([`reviews`]): the pool reviews the slot's attached head, and a call needs that head's
//! `approved` from the slot's reviewer or the main session. `merge_event` is the slots' log ([`rows`]), `merge_reviews`
//! their verdicts. Each concern is its own submodule; every public name is re-exported here, so callers name
//! `merge::slots::…` whichever file holds it.

mod calls;
mod notices;
mod plan;
mod queries;
mod reviews;
mod rows;
mod settle;
mod transitions;
mod views;

pub use calls::*;
pub use notices::*;
pub use plan::*;
pub use queries::*;
pub(crate) use queries::{
    link_base_of_slot_sql, link_merged_by_slot_sql, link_settled_by_slot_sql, settled_slot_sql,
    ticket_slot_approved_sql, ticket_slot_event_sql, ticket_slot_pr_sql,
};
pub use reviews::*;
pub(crate) use rows::merged_kinds_sql;
pub use rows::*;
pub use settle::*;
pub use transitions::*;
pub use views::*;

// Ticket and session lookups live in `store`; these paths stay because the guard and `cli/merge.rs` import them here.
pub use crate::store::sessions::orchestrator_name;
pub use crate::store::tickets::{
    ticket_id_of, ticket_session_of, ticket_slug_of as slug_of_ticket,
};
