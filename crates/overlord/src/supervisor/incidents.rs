//! Provider incidents, one row per session, written by overlordd's per-minute
//! `supervisor.pass` and what the main session is alerted on. An alert is mailed when the incident appears or its error
//! changes, and once when the session recovers: never one per minute. The supervisor never acts on an incident, it
//! reports it.

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;

use crate::telemetry::attributes::{
    GEN_AI_REQUEST_MODEL, HTTP_RESPONSE_STATUS_CODE, SESSION_PROFILE,
};
use crate::telemetry::otel::{AttrValue, Attrs, count_provider_error};

/// An incident as `status` and the panel print it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Incident {
    pub session: String,
    pub cleared: Option<String>,
    pub error: String,
    pub model: Option<String>,
    pub notified: Option<String>,
    pub retries: i64,
    pub profile: String,
    pub since: Option<String>,
}

/// One `supervisor_incidents` row.
#[derive(Debug, Clone, PartialEq)]
pub struct IncidentRecord {
    pub session: String,
    pub profile: String,
    pub model: Option<String>,
    pub error: String,
    pub retries: i64,
    pub since_ts: f64,
    pub notified_ts: Option<f64>,
    pub cleared_ts: Option<f64>,
}

const COLUMNS: &str = "session, profile, model, error, retries, since_ts, notified_ts, cleared_ts";

fn record_of(r: &Row<'_>) -> rusqlite::Result<IncidentRecord> {
    Ok(IncidentRecord {
        session: r.get(0)?,
        profile: r.get(1)?,
        model: r.get(2)?,
        error: r.get(3)?,
        retries: r.get(4)?,
        since_ts: r.get(5)?,
        notified_ts: r.get(6)?,
        cleared_ts: r.get(7)?,
    })
}

/// The workspace's incidents, live ones first, then recovered recent ones.
pub fn incidents(db: &Db, key: &str) -> Result<Vec<Incident>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM supervisor_incidents WHERE workspace=? ORDER BY cleared_ts, since_ts DESC"
    ))?;
    let rows = stmt
        .query_map([key], record_of)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|r| Incident {
            session: r.session,
            cleared: iso(r.cleared_ts),
            error: r.error,
            model: r.model,
            notified: iso(r.notified_ts),
            retries: r.retries,
            profile: r.profile,
            since: iso(Some(r.since_ts)),
        })
        .collect())
}

/// A provider error a pass read in a session file's tail.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub session: String,
    pub profile: String,
    pub model: Option<String>,
    pub error: String,
    pub retries: i64,
    pub since: f64,
    /// When the last failure of the run happened: the error the tail ends on.
    pub last: f64,
    /// The provider's HTTP status (429, 502, …) when the session entry carries one.
    pub status: Option<i64>,
}

/// Failed requests in a row that make a provider error an incident on their own.
pub const INCIDENT_MIN_RETRIES: i64 = 3;
/// Seconds from a run's first failure to its last that make it an incident with fewer failures.
pub const INCIDENT_MIN_SECONDS: f64 = 120.0;

/// Whether a sighting is an incident rather than a transient error: [`INCIDENT_MIN_RETRIES`] failures in a row, or a
/// run failing for [`INCIDENT_MIN_SECONDS`]. One dropped stream the session's next request gets past says nothing about
/// the provider; under the threshold the sighting counts as no error at all, so a live row below it recovers.
pub fn persistent(found: &Found) -> bool {
    found.retries >= INCIDENT_MIN_RETRIES || found.last - found.since >= INCIDENT_MIN_SECONDS
}

/// When this overlordd process started, from the process table; `None` when it cannot be read (nothing is then taken
/// for a restart's error).
pub fn process_boot_ts() -> Option<f64> {
    static BOOT: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    *BOOT.get_or_init(|| {
        let pid = sysinfo::get_current_pid().ok()?;
        let mut system = sysinfo::System::new().ok()?;
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        #[allow(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "a start time in seconds, far below f64's exact range"
        )]
        system.process(pid).map(|p| p.start_time() as f64)
    })
}

/// Whether an error first seen at `since` follows the overlordd boot at `boot` within `window` seconds: its own
/// restart cut the session's call, which is no provider fault.
pub fn from_restart(since: f64, boot: Option<f64>, window: f64) -> bool {
    boot.is_some_and(|b| since >= b && since - b <= window)
}

/// What a sighting means against the stored row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentChange {
    New,
    Changed,
    Recovered,
}

impl IncidentChange {
    pub const fn as_str(self) -> &'static str {
        match self {
            IncidentChange::New => "new",
            IncidentChange::Changed => "changed",
            IncidentChange::Recovered => "recovered",
        }
    }
}

/// One session's stored row, live or recovered, or `None` when it never had an incident.
pub fn incident_of(db: &Db, key: &str, session: &str) -> Result<Option<IncidentRecord>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM supervisor_incidents WHERE workspace=? AND session=?"),
            [key, session],
            record_of,
        )
        .optional()?)
}

/// What a pass's sighting means against the stored row, without writing: a new error, a changed one, a recovery of a
/// live row, or nothing to mail. The caller mails a change first and [`record`]s it only once the mail went.
pub fn classify(old: Option<&IncidentRecord>, found: Option<&Found>) -> Option<IncidentChange> {
    let Some(found) = found else {
        return old
            .filter(|o| o.cleared_ts.is_none())
            .map(|_| IncidentChange::Recovered);
    };
    let Some(old) = old else {
        return Some(IncidentChange::New);
    };
    if old.cleared_ts.is_none() && old.error == found.error {
        None
    } else {
        Some(IncidentChange::Changed)
    }
}

/// The attributes a new provider error is counted under: the session's profile, and the HTTP status and the model
/// when the session file named them.
fn provider_error_attrs(found: &Found) -> Attrs {
    let mut attrs = vec![(SESSION_PROFILE, AttrValue::Str(found.profile.clone()))];
    if let Some(status) = found.status {
        attrs.push((HTTP_RESPONSE_STATUS_CODE, AttrValue::Int(status)));
    }
    if let Some(model) = &found.model {
        attrs.push((GEN_AI_REQUEST_MODEL, AttrValue::Str(model.clone())));
    }
    attrs
}

/// Write what [`classify`] returned for this sighting; a `None` change on a live error refreshes its retries.
pub fn record(
    db: &Db,
    key: &str,
    session: &str,
    found: Option<&Found>,
    change: Option<IncidentChange>,
    now: f64,
) -> Result<(), Error> {
    if change == Some(IncidentChange::Recovered) {
        db.conn().execute(
            "UPDATE supervisor_incidents SET cleared_ts=? WHERE workspace=? AND session=?",
            params![now, key, session],
        )?;
        return Ok(());
    }
    let Some(found) = found else {
        return Ok(());
    };
    match change {
        Some(IncidentChange::New) => {
            count_provider_error(provider_error_attrs(found));
            db.conn().execute(
                "INSERT INTO supervisor_incidents (workspace, session, profile, model, error, retries, since_ts, notified_ts)
                 VALUES (?,?,?,?,?,?,?,?)",
                params![
                    key,
                    found.session,
                    found.profile,
                    found.model,
                    found.error,
                    found.retries,
                    found.since,
                    now
                ],
            )?;
        }
        Some(IncidentChange::Changed) => {
            db.conn().execute(
                "UPDATE supervisor_incidents SET profile=?, model=?, error=?, retries=?, since_ts=?, notified_ts=?, cleared_ts=NULL
                  WHERE workspace=? AND session=?",
                params![
                    found.profile,
                    found.model,
                    found.error,
                    found.retries,
                    found.since,
                    now,
                    key,
                    found.session
                ],
            )?;
        }
        Some(IncidentChange::Recovered) | None => {
            db.conn().execute(
                "UPDATE supervisor_incidents SET retries=?, since_ts=? WHERE workspace=? AND session=?",
                params![found.retries, found.since, key, found.session],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod restart_tests {
    use super::from_restart;

    #[test]
    fn an_error_within_the_window_after_overlordds_boot_is_its_restart_and_any_other_is_not() {
        let boot = Some(1_000.0);
        assert!(from_restart(1_000.0, boot, 60.0));
        assert!(from_restart(1_060.0, boot, 60.0));
        assert!(!from_restart(1_061.0, boot, 60.0), "past the window");
        assert!(!from_restart(999.0, boot, 60.0), "before the boot");
        assert!(!from_restart(1_010.0, None, 60.0), "boot unknown");
    }
}
