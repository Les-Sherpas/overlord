//! The sweeper: a standing session per workspace that goes through the open Keep in mind notes every few minutes (the
//! `sweeper-pass` schedule, a cron row like the supervisor's) and closes the ones whose end condition it verified,
//! with its evidence on the note (`pin resolve`). [`pass`] is the scheduled job: it decides what the sweeper is handed,
//! skips a tick while a run is going, aborts a run past its time cap and tells the others what was resolved
//! ([`broadcast`]); [`checks`] keeps what was checked and when, and each run's record. The keeper that holds the
//! session up is `orchestrator::keep::SWEEPER`.

pub mod broadcast;
pub mod checks;
pub mod pass;
