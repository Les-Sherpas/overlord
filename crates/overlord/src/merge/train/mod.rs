//! Merge trains: one pull request (the train) carries several slots that were ready or waiting on the same base. Its
//! session built the train branch from the base with each carried pull request merged on in order, and its own slot
//! holds the train's pull request. The train's slot is an ordinary one (its driver self-reviews the train head like any
//! slot, one call, one squash merge); `merge_train_member` records the slots it carries, which may have been ordered
//! before their pull requests existed. A carried slot keeps its own state (typically `ready`): it is never called on its
//! own. When the train merges, overlord marks each carried slot `merged`
//! (`merged-in-train`, remembering the commit) and closes the carried pull request on GitHub with "Merged in #<train>"
//! (`train_pass`). A carried slot taken out ([`drop_carried`]) or left behind when its train's slot is cancelled or its pull request closed
//! ([`dissolve_in`]) is `ready` again on its own head.
//!
//! The train's body names what it carries on a line `Carries #a, #b, #c`; an attach registers each named pull request's
//! slot not already carried (or dropped) by it. Taking one out is `merge_train_drop`, never an edit of the body.
//!
//! Each concern is its own submodule, as in [`super::slots`]: the rows and their queries ([`rows`]), the `Carries` line
//! ([`carries`]), the carriages ([`carried`]), the train's own life ([`lifecycle`]) and its view ([`views`]). Every
//! public name is re-exported here, so callers name `merge::train::…` whichever file holds it.

mod carried;
mod carries;
mod holds;
mod lifecycle;
mod rows;
mod views;

pub use carried::*;
pub use carries::*;
pub(crate) use holds::{
    bind_attached_output_in, bind_train_source_in, declared_branch, dispatch_blocker, hold_blocker,
    member_held_in, observe_train_input_in, pause_in, preserve_legacy_before_cancel_in,
    preserve_legacy_output_in, record_land_dispatch_in, record_land_rejection_in, record_source_in,
    refuse_replacing_reserved_pending,
};
pub use lifecycle::*;
pub use rows::*;
pub use views::*;
