//! The upgrade domain's job handler, and the daemon's start step that seeds its cron row.

use std::path::PathBuf;
use std::sync::PoisonError;

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Map, Value};

use super::advise::{AdviseDeps, UPGRADE_CRON, UPGRADE_SCHEDULE, advise_pass};
use super::source::UpgradeSource;
use crate::cron::seed::{CronSeed, ensure_host_cron};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler, payload_key};
use crate::store::workspaces::host_workspace;

/// `upgrade.advise`: is a newer release out, and the countdown or the handoff that follows from it. Payload
/// `{key}`; `{summary}`.
pub async fn upgrade_advise(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let key = payload_key(&p);
    let db_path: PathBuf = deps
        .db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .path()
        .to_owned();
    let advise = AdviseDeps::of(
        &db_path,
        &deps.env,
        &deps.clock,
        deps.rpc,
        UpgradeSource::of_host(),
    )?;
    advise_pass(&deps.db, &key, &advise).await
}

/// The job table this layer adds (`UPGRADE_HANDLERS`).
pub fn upgrade_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("upgrade.advise", handler(upgrade_advise))]
}

/// overlordd's start: add the every-five-minutes `upgrade-advise` cron row to its workspace
/// (`OVERLORD_UPGRADE_WORKSPACE`, `host_workspace`) if it has none. Without the row no hand-off is ever settled.
pub fn ensure_upgrade_schedule(db: &Db, env: &Env, now: f64) -> Result<String, Error> {
    let row = CronSeed {
        name: UPGRADE_CRON.to_owned(),
        schedule: UPGRADE_SCHEDULE.to_owned(),
        action: "upgrade.advise".to_owned(),
        args: Map::new(),
    };
    ensure_host_cron(
        db,
        &host_workspace(db, env, "OVERLORD_UPGRADE_WORKSPACE")?,
        &row,
        now,
    )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::*;

    #[test]
    fn adds_the_cron_row_once_and_leaves_an_edited_one_alone() {
        let db = testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/test/r', 1, 1);
                 INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES ('/test/r', 'Q', 'lead', 1, 1);",
            )
            .unwrap();
        let env = Env::empty().with("OVERLORD_UPGRADE_WORKSPACE", "/test/r");
        assert_eq!(ensure_upgrade_schedule(&db, &env, 1.0).unwrap(), "added");
        assert_eq!(ensure_upgrade_schedule(&db, &env, 2.0).unwrap(), "present");
        db.conn()
            .execute("UPDATE crons SET enabled=0 WHERE name='upgrade-advise'", [])
            .unwrap();
        assert_eq!(ensure_upgrade_schedule(&db, &env, 3.0).unwrap(), "present");
    }
}
