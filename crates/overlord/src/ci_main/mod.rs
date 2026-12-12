//! The watch on main's full-suite CI: after each merge Woodpecker runs `.woodpecker/` on main's new head (merges
//! themselves wait on nothing) and posts one GitHub commit status per workflow (`ci/woodpecker/push/<workflow>`);
//! overlordd reads those statuses through `gh api` once a round and turns a red main into a fix ticket.
//!
//! - [`github`]: main's history with each commit's Woodpecker statuses, and what they say together.
//! - [`woodpecker`]: the Woodpecker API, for what statuses cannot give: a restart, the failed steps and their logs.
//! - [`decide`]: what main's head means: wait, nothing, a restart to request, a failure to act on; and when it has no
//!   pipeline at all.
//! - [`state`]: which commits were already restarted or acted on, kept in `<state>/ci-main.json`.
//! - [`body`]: the ticket text: the failing workflows with a log excerpt, the merges since the last green pipeline, the
//!   flaky commits.
//! - [`pass`]: the boot loop's `ci_main` pass, joining them.

pub mod body;
pub mod decide;
pub mod github;
pub mod pass;
pub mod state;
pub mod woodpecker;
