//! Every action a job can name, published on its own so `cron` validates a row without the
//! handlers. TS's `janitor.sweep` is not one (plan Decision 3, the janitor is out of scope).

/// The declared actions, in TS's order.
pub const JOB_ACTIONS: [&str; 7] = [
    "backup.run",
    "supervisor.pass",
    "hindsight.retain",
    "memory.index",
    "upgrade.advise",
    "artifacts.clean",
    "sweeper.pass",
];
