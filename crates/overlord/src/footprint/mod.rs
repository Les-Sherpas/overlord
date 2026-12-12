//! `src/footprint/`: the footprint analysis. The read side the process queue prices requests by: the repository a
//! directory belongs to ([`git`]), the stored ranks and outcomes ([`store`]), where an analysis stands ([`status`]),
//! and the queue's door into them ([`ranked_for`]). The write side overlordd runs: the pure half of an analysis
//! ([`scan`]), the ranking model's setting ([`config`]), one analysis ([`analyse`]) and the runner that keeps one per
//! repository in flight ([`runner`]).

pub mod analyse;
pub mod config;
pub mod git;
pub mod ranked_for;
pub mod runner;
pub mod scan;
pub mod status;
pub mod store;
