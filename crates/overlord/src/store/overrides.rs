//! The provider fallback's override: a session on `model.fallback` for the rest of its current ticket, its own model
//! left exactly as it was. [`crate::swarm::fallback`] writes one when a turn ends on a provider failure and drops it
//! at the ticket boundary; a manual `session set-model` (or the panel's model picker) drops it too. The session listing
//! and the panel read them, so a temporary move never looks like a permanent setting.

use std::collections::BTreeMap;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use utoipa::ToSchema;

use super::sessions::RecordedModel;
use crate::locks::lock;

const UNCONFIRMED: &str = "unconfirmed model switch: ";

/// One session running on the fallback: which ticket it covers, the model to go back to, why it moved and when.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelOverride {
    pub session: String,
    /// The ticket it is scoped to; none for a session holding no ticket (it covers the turn it resumes).
    pub slug: Option<String>,
    /// The model its row held before the move, none when it ran the one it inherits: what the pass writes back when
    /// the row still records the fallback (migration 20's backfill carries it from the fallback mail).
    pub configured: Option<String>,
    /// The model to go back to: an exact ID or a legacy selector (never empty).
    pub back: String,
    pub back_effort: Option<String>,
    /// `back` is an opaque model ID, including when its last segment ends in an effort suffix.
    pub back_exact: bool,
    /// The fallback it runs now.
    pub model: String,
    /// Why, in the mail's words: `<kind>: <the error's first line>`.
    pub reason: String,
    /// When the pass moved it, epoch seconds; the same field the boundary reads.
    pub since: f64,
}

impl ModelOverride {
    pub(crate) fn rollback(&self) -> RecordedModel<'_> {
        if self.back_exact || self.back_effort.is_some() {
            RecordedModel::Exact {
                model: &self.back,
                effort: self.back_effort.as_deref(),
            }
        } else {
            RecordedModel::Legacy(&self.back)
        }
    }

    pub(crate) fn unconfirmed(&self) -> bool {
        self.reason.starts_with(UNCONFIRMED)
    }
}

/// A [`ModelOverride`] as the session listing and the panel print it: `since` as an ISO string, like every other time.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ModelOverrideView {
    pub session: String,
    #[schema(required = true)]
    pub slug: Option<String>,
    #[schema(required = true)]
    pub configured: Option<String>,
    pub back: String,
    pub model: String,
    pub reason: String,
    pub since: String,
}

impl From<&ModelOverride> for ModelOverrideView {
    fn from(o: &ModelOverride) -> ModelOverrideView {
        ModelOverrideView {
            session: o.session.clone(),
            slug: o.slug.clone(),
            configured: o.configured.clone(),
            back: o
                .back_effort
                .as_ref()
                .map_or_else(|| o.back.clone(), |effort| format!("{}:{effort}", o.back)),
            model: o.model.clone(),
            reason: o.reason.clone(),
            since: iso(Some(o.since)).unwrap_or_default(),
        }
    }
}

const COLUMNS: &str =
    "session, slug, configured, back, model, reason, set_ts, back_effort, back_exact";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ModelOverride> {
    Ok(ModelOverride {
        session: r.get(0)?,
        slug: r.get(1)?,
        configured: r.get(2)?,
        back: r.get(3)?,
        model: r.get(4)?,
        reason: r.get(5)?,
        since: r.get(6)?,
        back_effort: r.get(7)?,
        back_exact: r.get(8)?,
    })
}

/// The override a session runs under, or none.
pub fn override_of(db: &Db, key: &str, session: &str) -> Result<Option<ModelOverride>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM model_overrides WHERE workspace=? AND session=?"),
            [key, session],
            row,
        )
        .optional()?)
}

/// Every override of a workspace, by session.
pub fn overrides_of(db: &Db, key: &str) -> Result<BTreeMap<String, ModelOverride>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM model_overrides WHERE workspace=?"
    ))?;
    let rows = stmt
        .query_map([key], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(|o| (o.session.clone(), o)).collect())
}

/// Record `over` as the session's override, replacing any it had (one session, one override).
pub fn put_override(db: &Db, key: &str, over: &ModelOverride) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO model_overrides (workspace, session, slug, configured, back, model, reason, set_ts, back_effort,
           back_exact) VALUES (?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(workspace, session) DO UPDATE SET
           slug=excluded.slug, configured=excluded.configured, back=excluded.back,
           model=excluded.model, reason=excluded.reason, set_ts=excluded.set_ts, back_effort=excluded.back_effort,
           back_exact=excluded.back_exact",
        rusqlite::params![
            key,
            over.session,
            over.slug,
            over.configured,
            over.back,
            over.model,
            over.reason,
            over.since,
            over.back_effort,
            over.back_exact,
        ],
    )?;
    Ok(())
}

/// Under the session's model lock, record the original rollback before sending a switch. A crash or unanswered
/// switch leaves it recoverable; a confirmed refusal restores the previous override's scope and timestamp.
pub(crate) async fn move_under_override(
    db: &Mutex<Db>,
    key: &str,
    mut next: ModelOverride,
    previous: Option<&ModelOverride>,
    switch: impl Future<Output = Result<(), Error>>,
) -> Result<Result<(), Error>, Error> {
    let pending = format!("{UNCONFIRMED}{}", next.reason);
    let reason = std::mem::replace(&mut next.reason, pending);
    {
        let db = lock(db);
        if override_of(&db, key, &next.session)?.as_ref() != previous {
            return Ok(Err(Error::refused("the session's model override changed")));
        }
        put_override(&db, key, &next)?;
    }

    let result = switch.await;
    if matches!(&result, Err(Error::Unanswered(_))) {
        return Ok(result);
    }

    let db = lock(db);
    if override_of(&db, key, &next.session)?.as_ref() == Some(&next) {
        match (&result, previous) {
            (Ok(()), _) => {
                next.reason = reason;
                put_override(&db, key, &next)?;
            }
            (Err(_), Some(previous)) => put_override(&db, key, previous)?,
            (Err(_), None) => {
                drop_override(&db, key, &next.session)?;
            }
        }
    }
    Ok(result)
}

/// Drop the session's override: it runs its own model again. Whether one was there.
pub fn drop_override(db: &Db, key: &str, session: &str) -> Result<bool, Error> {
    Ok(db.conn().execute(
        "DELETE FROM model_overrides WHERE workspace=? AND session=?",
        [key, session],
    )? > 0)
}
