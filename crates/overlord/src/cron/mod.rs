//! `src/cron/**`: the cron trigger (`trigger`, croner's crontab on the Europe/Paris wall clock); the `crons` table
//! (`row`, `index`), its scheduler and change feed (`scheduler`), the rows seeded by default (`seed`), where a
//! scheduled run stands (`run`) and the Schedules settings (`settings`).

pub mod index;
pub mod row;
pub mod run;
pub mod scheduler;
pub mod seed;
pub mod settings;
pub mod trigger;
