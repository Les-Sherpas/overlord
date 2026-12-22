//! Overlords: per-ticket watchers that read the turns since their last run and keep a JSON progress state
//! (`TicketState`), plus the lifecycle that starts, re-arms and stops them. The percentage is not the model's alone:
//! the milestones overlord already holds set the band it may live in (`progress`).

pub mod calibration;
pub mod call;
pub mod eval;
pub mod loop_;
mod native;
pub mod progress;
pub mod run;
pub mod state;
pub mod store;

pub(crate) use crate::model::gateway::is_exact_effort as is_native_effort;
