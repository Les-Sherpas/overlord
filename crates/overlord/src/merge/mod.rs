//! Merging: the merge slots a session orders early and an orchestrator calls (`slots`), the land that merges a called
//! slot through the GitHub API, no session ever merging (`land`), the attach of a slot's pull
//! request, named by its session or found on its branch (`attach`), the one GitHub read per repository a round makes
//! (`gh_batch`), the daemon pass that settles and lands them (`pass`) and files
//! a merged PR's reports as artifacts (`report_artifacts`), the merge rows that follow a repository's links to its new name (`repo_moves`), the notices that tell the orchestrator a slot is callable and chase one left
//! uncalled (`callable`) or that a check failed (`ci_red`), the check of the paths a repository declares sequenced
//! (`sequenced`: a head whose base changed one since its branch point is renumbered by the orchestrator at its call),
//! what a slot lands by (`policy`: `merge.auto-merge`, the `gh` account per
//! owner, the merge method), what a slot reads off GitHub (`gh`), the merge trains that carry several
//! slots in one pull request (`train`, settled by `train_pass`), and the gate that refuses a head whose tree deletes the
//! repository (`mass_deletion`). A slot self-reviewed clean and green on its head is marked ready by overlordd itself
//! (`auto_ready`) unless its session holds it. A slot whose pull request conflicts with its base is told once, by a
//! fixed notice, to rebase (`rebase_needed`).

pub mod admin_grants;
pub mod attach;
pub mod auto_ready;
pub mod callable;
pub mod ci;
pub mod ci_red;
pub mod ecluse;
pub mod facts;
pub mod gh;
pub mod gh_batch;
pub mod gh_rest;
pub mod ladder;
pub mod land;
pub mod link_notice;
pub mod mass_deletion;
pub mod pass;
pub mod policy;
pub mod post_merge;
pub mod push_grants;
pub mod ready_gate;
pub mod rebase_needed;
pub mod renumber;
pub mod repo_moves;
pub mod report_artifacts;
pub(crate) mod review_eligibility;
pub(crate) mod review_target;
pub mod sequenced;
pub mod slots;
pub mod train;
pub mod train_pass;
