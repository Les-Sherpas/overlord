//! The provider fallback's override: a session on `model.fallback` for the rest of its current ticket, its own model
//! left exactly as it was. [`crate::swarm::fallback`] writes one when a turn ends on a provider failure and drops it
//! at the ticket boundary; a manual `session set-model` (or the panel's model picker) drops it too. The session listing
//! and the panel read them, so a temporary move never looks like a permanent setting.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use utoipa::ToSchema;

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

/// Drop the session's override: it runs its own model again. Whether one was there.
pub fn drop_override(db: &Db, key: &str, session: &str) -> Result<bool, Error> {
    Ok(db.conn().execute(
        "DELETE FROM model_overrides WHERE workspace=? AND session=?",
        [key, session],
    )? > 0)
}
