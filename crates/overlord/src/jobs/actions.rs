//! Every action a job can name, published on its own so `cron` validates a row without the
//! handlers. There is no `janitor.sweep`: the janitor is out of the product.

use overlord_core::compare::compare_strings;

/// The declared actions.
pub const JOB_ACTIONS: [&str; 7] = [
    "backup.run",
    "supervisor.pass",
    "hindsight.retain",
    "memory.index",
    "upgrade.advise",
    "artifacts.clean",
    // A user schedule's firing (`cron::dispatch`).
    "schedule.dispatch",
];

/// [`JOB_ACTIONS`] sorted, as the refusals list them.
pub fn sorted_job_actions() -> Vec<&'static str> {
    let mut known = JOB_ACTIONS.to_vec();
    known.sort_by(|a, b| compare_strings(a, b));
    known
}
