//! The workspace's scheduled job, overlordd code a cron row fires with no session behind it, and the
//! name the user's notices come from. A job runs in a workspace while its cron row exists and is enabled;
//! its state is one `job_state` row. TS's second job, the janitor, is not ported (design "Out of scope").

/// The `from` of the user's notices.
pub const USER_SENDER: &str = "the user";

/// The user's principal: who acted when the user did, as overlord stores it (a client token's kind, the default web
/// subject, an audit row's subject, an upgrade's or an untracked process's `by`).
pub const USER_PRINCIPAL: &str = "user";

/// A scheduled job (`JOB_NAMES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobName {
    Supervisor,
    Sweeper,
}

impl JobName {
    /// Its name in TS's `JOB_NAMES`.
    pub const fn name(self) -> &'static str {
        match self {
            JobName::Supervisor => "supervisor",
            JobName::Sweeper => "sweeper",
        }
    }
}

/// What a job is: its icon, its run's vocabulary term, its cron row, the action that row queues, its schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobSpec {
    pub icon: &'static str,
    /// The vocabulary term for one of its runs: the panel's `Supervisor pass`.
    pub run: &'static str,
    /// The cron row that fires it, in every workspace that runs it.
    pub cron: &'static str,
    /// The job that row queues.
    pub action: &'static str,
    /// The schedule a seeded or hand-added row gets, on the scheduler's Europe/Paris wall clock.
    pub schedule: &'static str,
}

const SUPERVISOR: JobSpec = JobSpec {
    icon: "👷",
    run: "pass",
    cron: "supervisor-pass",
    action: "supervisor.pass",
    schedule: "* * * * *",
};

/// The sweeper's pass: every five minutes, the Keep in mind notes handed to the sweeper session.
const SWEEPER: JobSpec = JobSpec {
    icon: "🧹",
    run: "pass",
    cron: "sweeper-pass",
    action: "sweeper.pass",
    schedule: "*/5 * * * *",
};

/// Every job and its spec, in `JOB_NAMES` order.
pub const JOBS: [(JobName, JobSpec); 2] = [
    (JobName::Supervisor, SUPERVISOR),
    (JobName::Sweeper, SWEEPER),
];

/// `JOBS[name]`.
pub fn job_spec(name: JobName) -> &'static JobSpec {
    match name {
        JobName::Supervisor => &SUPERVISOR,
        JobName::Sweeper => &SWEEPER,
    }
}

#[cfg(test)]
mod tests {
    use super::{JOBS, JobName, job_spec};

    #[test]
    fn the_supervisor_and_the_sweeper_are_the_jobs() {
        let spec = job_spec(JobName::Supervisor);
        assert_eq!(JobName::Supervisor.name(), "supervisor");
        assert_eq!(
            (spec.icon, spec.run, spec.cron, spec.action, spec.schedule),
            (
                "👷",
                "pass",
                "supervisor-pass",
                "supervisor.pass",
                "* * * * *"
            )
        );
        let sweeper = job_spec(JobName::Sweeper);
        assert_eq!(
            (sweeper.cron, sweeper.action, sweeper.schedule),
            ("sweeper-pass", "sweeper.pass", "*/5 * * * *")
        );
        assert_eq!(JOBS.len(), 2);
    }
}
