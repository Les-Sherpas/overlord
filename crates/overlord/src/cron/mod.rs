//! `src/cron/**`: the cron trigger (`trigger`, croner's crontab on the Europe/Paris wall clock); the `crons` table
//! (`row`, `index`), its scheduler and change feed (`scheduler`), the rows seeded by default (`seed`), where a
//! scheduled run stands (`run`) and the Schedules settings (`settings`). The user's own schedules (`user`), the job a
//! firing of one runs (`dispatch`), and a schedule read from words (`explain`, `describe`).

pub mod describe;
pub mod dispatch;
pub mod explain;
pub mod index;
pub mod row;
pub mod run;
pub mod scheduler;
pub mod seed;
pub mod settings;
pub mod trigger;
pub mod user;
