#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod github;
mod guard_builds;
mod guard_gaps_gh;
mod guard_gaps_shell;
mod guard_gaps_tools;
mod guard_launches_spend;
mod guard_rule_switches;
mod guard_rules;
mod guard_support;
mod placement;
mod ticket_history;
