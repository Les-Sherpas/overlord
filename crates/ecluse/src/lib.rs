//! écluse, the Les-Sherpas merge queue. Design: crates/ecluse/README.md and docs/ecluse/.
//!
//! [`engine`] is the queue; [`git`] builds and pushes candidates; [`github`] is everything asked of GitHub; [`ci`]
//! judges a candidate's checks; [`store`] is the SQLite file; [`api`] the HTTP API; [`cli`] the verbs.

pub mod api;
pub mod ci;
pub mod cli;
pub mod config;
pub mod engine;
pub mod git;
pub mod github;
pub mod metrics;
pub mod model;
pub mod store;
