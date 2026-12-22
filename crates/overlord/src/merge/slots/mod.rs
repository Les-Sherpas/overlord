//! Merge slots: a session orders one as soon as it knows it will open a pull request ([`order`]), attaches the pull
//! request when it exists ([`attach`]) and refreshes or holds it ([`refresh`]); overlordd reviews each head itself
//! (`merge::head_review`) and marks it ready once its newest review left no finding open and it is green
//! ([`auto_ready`], `merge::auto_ready`), its session only to requeue or override CI, and the
//! orchestrator alone calls it ([`call`]) for a while ([`extend`] renews it, [`revoke`] takes it back). A call starts
//! overlord's land of the slot ([`super::land`]): overlordd brings its branch up to date, waits for its checks and merges
//! it through the GitHub API. No session ever merges, and the guard refuses every `gh pr merge`.
//!
//! A land that runs out is `expired`; the session's `merge update --ready` requeues the slot on its current head, keeping
//! its place in the queue. The settle pass ([`super::pass`]) follows GitHub: merged, closed, a head that moved while the
//! slot waited or landed (which sends it back to `preparing`), a red check. [`plan`] is the order the orchestrator calls
//! slots in: called ones first, then ready (small before large), then preparing and ordered, a ready slot that shares a
//! change with an earlier ready or called one deferred behind it (see [`shared_change`]: the files both heads change once
//! read, else the declared areas; a slot with no pull request never defers one), `merge.auto-merge` being `no` and a
//! dependency that is not merged keeping a slot out of the order.
//!
//! The reviews of a head live here too ([`self_review`], `merge_self_reviews`): overlord's own (session `overlord`) or
//! one the holder records with `merge_review`; `ready` needs one on the current head. `merge_event` is
//! the slots' log ([`rows`]). Each concern is its own submodule; every public name is re-exported here, so callers name
//! `merge::slots::…` whichever file holds it.

mod called;
mod calls;
mod dependencies;
mod notices;
mod plan;
mod queries;
mod rows;
mod self_review;
mod settle;
mod stalled;
mod transitions;
mod views;

pub(crate) use called::{CalledChange, change_called};
pub use calls::*;
pub use notices::*;
pub use plan::*;
pub use queries::*;
pub(crate) use queries::{
    link_base_of_slot_sql, link_merged_by_slot_sql, link_settled_by_slot_sql, settled_slot_sql,
    ticket_slot_event_sql, ticket_slot_pr_sql, ticket_slot_self_reviewed_sql,
};
pub(crate) use rows::merged_kinds_sql;
pub use rows::*;
pub(crate) use self_review::self_review_refusal;
pub use self_review::{
    NewSelfReview, ReviewTool, SelfReview, record_self_review, self_review_label, self_review_on,
};
pub use settle::*;
pub use stalled::*;
pub use transitions::*;
pub use views::*;
