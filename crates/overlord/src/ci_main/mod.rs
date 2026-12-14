//! The watch on main's full-suite CI: after each merge GitHub Actions runs the `main` and `release` workflows on
//! main's new head (merges themselves wait on nothing) and posts one check run per job (`main / <job>`,
//! `release / <job>`); overlordd reads those check runs through `gh api` once a round and turns a red main into a fix
//! ticket.
//!
//! - [`github`]: main's history with each commit's check runs, and what they say together.
//! - [`actions`]: GitHub Actions through `gh`, for what check runs cannot give: a restart, the failed jobs and their
//!   logs.
//! - [`decide`]: what main's head means: wait, nothing, a restart to request, a failure to act on; and when it has no
//!   check at all.
//! - [`state`]: which commits were already restarted or acted on, kept in `<state>/ci-main.json`.
//! - [`body`]: the ticket text: the failing checks with a log excerpt, the merges since the last green run, the flaky
//!   commits.
//! - [`pass`]: the boot loop's `ci_main` pass, joining them.

pub mod actions;
pub mod body;
pub mod decide;
pub mod github;
pub mod pass;
pub mod state;
