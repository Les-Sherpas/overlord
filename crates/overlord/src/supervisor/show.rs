//! `overlord supervisor show`, the supervisor pass's last run and what its cron row did last.

use overlord_core::Error;
use overlord_core::jobs::JobName;
use overlord_core::state::iso;
use overlord_db::Db;
use serde_json::{Value, json};

use super::tickets::js_round;
use crate::store::job_state::{last_end, require_job_fire};

/// `{last_fire, last_pass, pass_age_s}`: the `supervisor-pass` row's last firing, the last pass's end and its age.
/// Refused on a workspace that runs no supervisor job.
pub fn show(db: &Db, key: &str, now: f64) -> Result<Value, Error> {
    let last_fire = require_job_fire(db, key, JobName::Supervisor)?;
    let end = last_end(db, key, JobName::Supervisor)?;
    Ok(json!({
        "last_fire": last_fire.json(),
        "last_pass": iso(end),
        "pass_age_s": end.map(|end| js_round(now - end)),
    }))
}
