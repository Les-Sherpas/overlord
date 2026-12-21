//! `src/supervisor/`: overlordd's per-minute supervisor pass, a scheduled job (`supervisor.pass`, the
//! `supervisor-pass` cron row), and what `overlord supervisor show|tickets` read. Not the agent child supervisor
//! (`rpc::supervisor`).

pub mod handlers;
pub mod incidents;
pub mod pass;
pub mod push;
pub mod show;
pub mod stagnation;
pub mod stalls;
pub mod tickets;
