//! The workspace's sessions: every agent child overlord runs, one `sessions` row each, whatever its profile. The main
//! session (`main = 1`, profile `lead`) is the workspace's main session; a worker holds tickets; a standing profile's session
//! (the orchestrator) is the only live one of its profile. A worker's load and idleness are computed by
//! query: its open tickets (`subjects.closed_ts IS NULL`), its queue, oldest first. `gone_ts` is the pane-gone
//! debounce (#628): the reconcile and alert passes record each read through [`record_pane_read`], readers ask
//! [`pane_gone`].

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Serialize, Serializer};

use super::overrides::{ModelOverride, ModelOverrideView, overrides_of};
use super::stored::stored_int;
use super::tickets::{TicketLoad, ticket_load_of, ticket_open_slugs_of, ticket_rename_session};
use super::workspaces::{assert_workspace, list_workspaces};
use crate::config::stored::CAPACITY_SCALE_IN;
use crate::merge::slots::Slot;
use crate::merge::train::Train;
use crate::profile::Profile;
use crate::session_files::session::SessionModel;

/// The default idle minutes before scale-in; a workspace's `capacity.scale-in` setting overrides it.
pub const SCALE_IN_MINUTES: i64 = 15;
/// How long a session's pane must read absent before it counts as gone. Every upgrade restarts the session host,
/// and its panes come back within seconds: a single absent read is that restart, not a dead session.
pub const GONE_SECONDS: f64 = 60.0;

/// One `sessions` row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub workspace: String,
    pub name: String,
    pub profile: Option<Profile>,
    pub main: bool,
    pub pane: Option<String>,
    pub home: Option<String>,
    pub brief: Option<String>,
    /// Its own model; none runs the workspace's.
    pub model: Option<String>,
    #[serde(skip)]
    pub model_effort: Option<String>,
    #[serde(skip)]
    pub(crate) model_exact: bool,
    pub session_file: Option<String>,
    pub created_ts: f64,
    pub joined_ts: Option<f64>,
    pub last_activity_ts: Option<f64>,
    pub retired_ts: Option<f64>,
    pub gone_ts: Option<f64>,
    pub idle_ts: f64,
    pub scan_start_ts: Option<f64>,
    pub scan_end_ts: Option<f64>,
}

impl Session {
    /// Display only: a concatenated label may also be another model's literal ID.
    pub(crate) fn model_label(&self) -> Option<std::borrow::Cow<'_, str>> {
        self.model.as_deref().map(|model| match &self.model_effort {
            Some(effort) => std::borrow::Cow::Owned(format!("{model}:{effort}")),
            None => std::borrow::Cow::Borrowed(model),
        })
    }
}

const COLUMNS: &str = "workspace, name, profile, main, pane, home, brief, model, session_file, created_ts, \
                       joined_ts, last_activity_ts, retired_ts, gone_ts, idle_ts, scan_start_ts, scan_end_ts, model_effort, model_exact";

fn session_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    let profile: Option<String> = r.get(2)?;
    Ok(Session {
        workspace: r.get(0)?,
        name: r.get(1)?,
        profile: profile.as_deref().and_then(Profile::parse),
        main: r.get(3)?,
        pane: r.get(4)?,
        home: r.get(5)?,
        brief: r.get(6)?,
        model: r.get(7)?,
        session_file: r.get(8)?,
        created_ts: r.get(9)?,
        joined_ts: r.get(10)?,
        last_activity_ts: r.get(11)?,
        retired_ts: r.get(12)?,
        gone_ts: r.get(13)?,
        idle_ts: r.get(14)?,
        scan_start_ts: r.get(15)?,
        scan_end_ts: r.get(16)?,
        model_effort: r.get(17)?,
        model_exact: r.get(18)?,
    })
}

/// Whose sessions a listing keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScope {
    /// The worker and documentalist sessions: the ones that hold tickets.
    TicketSessions,
    /// Every profile, the standing ones included.
    Every,
    /// One profile's sessions.
    Only(Profile),
}

/// Which rows the listing keeps: retired ones are history, the main session is listed only when asked, and a scope
/// keeps the sessions of its profiles only. The default lists the live ticket sessions.
#[derive(Debug, Clone, Copy)]
pub struct ListOptions {
    pub include_retired: bool,
    pub scope: ListScope,
    pub include_main: bool,
}

impl Default for ListOptions {
    fn default() -> ListOptions {
        ListOptions {
            include_retired: false,
            scope: ListScope::TicketSessions,
            include_main: false,
        }
    }
}

/// A listed session with what the listing computes beside its row: its open tickets, whether it is idle and since
/// when, whether it is a scale-in candidate, and its provider fallback.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLoad {
    pub session: Session,
    /// The slugs of its open tickets, space-separated, in queue order (`created_ts`, then slug).
    pub open_subjects: String,
    pub idle: bool,
    pub idle_since: Option<String>,
    pub scale_in: bool,
    /// The provider fallback it runs under right now: a temporary move for one ticket, its own model untouched.
    pub fallback: Option<ModelOverride>,
}

/// A listed session reads as its row.
impl std::ops::Deref for SessionLoad {
    type Target = Session;

    fn deref(&self) -> &Session {
        &self.session
    }
}

/// How the CLI and the API print one listed session.
#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct LoadView<'a> {
    name: &'a str,
    #[schema(required = true)]
    profile: Option<Profile>,
    main: bool,
    #[schema(required = true)]
    pane: Option<&'a str>,
    #[schema(required = true)]
    home: Option<&'a str>,
    #[schema(required = true)]
    tab: Option<&'a str>,
    #[schema(required = true)]
    brief: Option<&'a str>,
    #[schema(required = true)]
    model: Option<&'a str>,
    #[schema(required = true)]
    joined: Option<String>,
    #[schema(required = true)]
    last_activity: Option<String>,
    #[schema(required = true)]
    retired: Option<String>,
    open_subjects: &'a str,
    idle: bool,
    #[schema(required = true)]
    idle_since: Option<&'a str>,
    scale_in: bool,
    #[schema(required = true)]
    fallback: Option<ModelOverrideView>,
}

/// A listed session's schema is its `LoadView`'s: the two serialize alike.
impl utoipa::PartialSchema for SessionLoad {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <LoadView<'static> as utoipa::PartialSchema>::schema()
    }
}

impl utoipa::ToSchema for SessionLoad {
    fn schemas(
        schemas: &mut Vec<(
            String,
            utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
        )>,
    ) {
        <LoadView<'static> as utoipa::ToSchema>::schemas(schemas);
    }
}

impl Serialize for SessionLoad {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let s = &self.session;
        let model = s.model_label();
        LoadView {
            name: &s.name,
            profile: s.profile,
            main: s.main,
            pane: s.pane.as_deref(),
            home: s.home.as_deref(),
            tab: None,
            brief: s.brief.as_deref(),
            model: model.as_deref(),
            joined: iso(s.joined_ts),
            last_activity: iso(s.last_activity_ts),
            retired: iso(s.retired_ts),
            open_subjects: &self.open_subjects,
            idle: self.idle,
            idle_since: self.idle_since.as_deref(),
            scale_in: self.scale_in,
            fallback: self.fallback.as_ref().map(ModelOverrideView::from),
        }
        .serialize(serializer)
    }
}

/// What `add_session` records; an omitted field keeps the recorded value.
#[derive(Debug, Clone, Copy, Default)]
pub struct NewSession<'a> {
    pub name: &'a str,
    pub profile: Option<Profile>,
    pub main: bool,
    pub pane: Option<&'a str>,
    pub home: Option<&'a str>,
    pub brief: Option<&'a str>,
    /// The model it starts on.
    pub model: Option<&'a str>,
    pub model_effort: Option<&'a str>,
    /// The model is an exact ID even if its effort is absent.
    pub model_exact: bool,
}

/// Record where session `name` of `key` runs: the node named `node` (placed there at its spawn, or moved there), or
/// this machine (`None`, moved back). Restore starts only a session of this machine ([`node_sessions`]).
pub fn set_session_node(db: &Db, key: &str, name: &str, node: Option<&str>) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE sessions SET node=? WHERE workspace=? AND name=?",
        rusqlite::params![node, key, name],
    )?;
    Ok(())
}

/// The node the session in `pane` runs on, by name; `None` for a session of this machine. A session's name is its pane
/// and is unique across workspaces.
pub fn node_of_pane(db: &Db, pane: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT node FROM sessions WHERE pane=? AND node IS NOT NULL LIMIT 1",
            [pane],
            |row| row.get(0),
        )
        .optional()?)
}

/// True when `pane` runs some workspace's main session.
pub fn is_main_pane(db: &Db, pane: &str) -> Result<bool, Error> {
    let found: Option<i64> = db
        .conn()
        .query_row(
            "SELECT 1 AS one FROM sessions WHERE main=1 AND pane=?1 LIMIT 1",
            [pane],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn no_session(key: &str, name: &str) -> Error {
    Error::refused(format!(
        "no session {} in workspace {}",
        repr(name),
        repr(key)
    ))
}

#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "minutes × 60 as seconds: far below 2^53"
)]
fn seconds(minutes: i64) -> f64 {
    minutes.saturating_mul(60) as f64
}

/// The rows `opts` keeps, without their load, in creation order.
pub fn sessions(db: &Db, key: &str, opts: ListOptions) -> Result<Vec<Session>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM sessions WHERE workspace=?1 {} {} {} ORDER BY created_ts, name",
        if opts.include_retired {
            ""
        } else {
            "AND retired_ts IS NULL"
        },
        if opts.include_main { "" } else { "AND main=0" },
        match opts.scope {
            ListScope::Every => "",
            ListScope::TicketSessions => "AND profile IN ('worker','documentalist')",
            ListScope::Only(_) => "AND profile=?2",
        },
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = match opts.scope {
        ListScope::Only(p) => stmt.query_map(rusqlite::params![key, p.name()], session_row)?,
        ListScope::Every | ListScope::TicketSessions => {
            stmt.query_map(rusqlite::params![key], session_row)?
        }
    }
    .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The workspace's standing sessions (`Profile::STANDING` order); a profile never
/// spawned has none.
pub fn standing_sessions(db: &Db, key: &str) -> Result<Vec<Session>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM sessions WHERE workspace=? AND profile=? AND retired_ts IS NULL ORDER BY created_ts, name"
    ))?;
    let mut out = Vec::new();
    for p in Profile::STANDING {
        let rows = stmt
            .query_map(rusqlite::params![key, p.name()], session_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        out.extend(rows);
    }
    Ok(out)
}

/// Sessions with load and idleness. `idle`: holds no open ticket and is not retired. `idle_since`: the latest of its
/// tickets' close (or creation, for one never closed), its join and its registration. `scale_in`: idle for the
/// workspace's `capacity.scale-in` minutes or more.
pub fn list_sessions(
    db: &Db,
    key: &str,
    now: f64,
    opts: ListOptions,
) -> Result<Vec<SessionLoad>, Error> {
    let rows = sessions(db, key, opts)?;
    let scale_in = seconds(stored_int(db, key, CAPACITY_SCALE_IN, SCALE_IN_MINUTES)?);
    let mut out = Vec::with_capacity(rows.len());
    for session in rows {
        let TicketLoad {
            open,
            open_slugs,
            last_ts,
        } = ticket_load_of(db, key, &session.name)?;
        let idle_since = session
            .created_ts
            .max(session.joined_ts.unwrap_or(0.0))
            .max(last_ts.unwrap_or(0.0));
        let idle = open == 0 && session.retired_ts.is_none();
        out.push(SessionLoad {
            session,
            open_subjects: open_slugs.unwrap_or_default(),
            idle,
            idle_since: if idle { iso(Some(idle_since)) } else { None },
            scale_in: idle && now - idle_since >= scale_in,
            fallback: None,
        });
    }
    for (name, over) in overrides_of(db, key)? {
        if let Some(row) = out.iter_mut().find(|r| r.session.name == name) {
            row.fallback = Some(over);
        }
    }
    Ok(out)
}

pub fn read_session(db: &Db, key: &str, name: &str) -> Result<Option<Session>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM sessions WHERE workspace=? AND name=?"),
            [key, name],
            session_row,
        )
        .optional()?)
}

/// Why a child of `name` in `key` must not run: its `sessions` row is gone (deleted, or renamed to another session in
/// place) or retired. Its token proves nothing then ([`is_member`]): every verb it calls answers 401.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum NoRecord {
    Absent,
    Retired,
}

impl NoRecord {
    /// The reason, for a log line or a refusal.
    pub fn why(self) -> &'static str {
        match self {
            NoRecord::Absent => {
                "its workspace has no sessions row for it (removed or renamed to another session)"
            }
            NoRecord::Retired => "its sessions row is retired",
        }
    }
}

/// `None` while `key` has a live row for `name`; else why a child of it must not run.
pub fn no_record(db: &Db, key: &str, name: &str) -> Result<Option<NoRecord>, Error> {
    let retired: Option<bool> = db
        .conn()
        .query_row(
            "SELECT retired_ts IS NOT NULL FROM sessions WHERE workspace=? AND name=?",
            [key, name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match retired {
        None => Some(NoRecord::Absent),
        Some(true) => Some(NoRecord::Retired),
        Some(false) => None,
    })
}

/// True when `key` has a session named `name` that is not retired: membership only, whatever runs in its home.
pub fn is_member(db: &Db, key: &str, name: &str) -> Result<bool, Error> {
    Ok(read_session(db, key, name)?.is_some_and(|s| s.retired_ts.is_none()))
}

/// The session named `name`, in `key` or in any workspace; none when none; refused when two workspaces hold the name.
pub fn find_session(db: &Db, name: &str, key: Option<&str>) -> Result<Option<Session>, Error> {
    let keys = match key {
        Some(key) => vec![key.to_owned()],
        None => list_workspaces(db)?.into_iter().map(|w| w.key).collect(),
    };
    let mut found = Vec::new();
    for k in &keys {
        if let Some(s) = read_session(db, k, name)? {
            found.push(s);
        }
    }
    if found.len() > 1 {
        let workspaces: Vec<&str> = found.iter().map(|s| s.workspace.as_str()).collect();
        return Err(Error::refused(format!(
            "{} is in {}: name the project",
            repr(name),
            workspaces.join(" and ")
        )));
    }
    Ok(found.into_iter().next())
}

/// The workspace's main session; refused when the workspace has none.
pub fn main_session(db: &Db, key: &str) -> Result<Session, Error> {
    assert_workspace(db, key)?;
    db.conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM sessions WHERE workspace=? AND main=1"),
            [key],
            session_row,
        )
        .optional()?
        .ok_or_else(|| {
            Error::refused(format!(
                "workspace {} has no main session: run `overlord init`",
                repr(key)
            ))
        })
}

/// The name of the workspace's main session.
pub fn main_name(db: &Db, key: &str) -> Result<String, Error> {
    main_session(db, key).map(|s| s.name)
}

/// The name of the workspace's main session as recorded; `None` while it has none (no refusal, no workspace check).
pub fn recorded_main_name(db: &Db, key: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT name FROM sessions WHERE workspace=? AND main=1",
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

/// The workspace whose main session `name` is; none when it is no workspace's.
pub fn workspace_of_main(db: &Db, name: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT workspace FROM sessions WHERE main=1 AND name=? ORDER BY workspace LIMIT 1",
            [name],
            |r| r.get(0),
        )
        .optional()?)
}

/// The live session of standing `profile`, or none.
pub fn live_standing(db: &Db, key: &str, profile: Profile) -> Result<Option<Session>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM sessions WHERE workspace=? AND profile=? AND retired_ts IS NULL"
            ),
            rusqlite::params![key, profile.name()],
            session_row,
        )
        .optional()?)
}

/// Refused unless `name` is a worker or a bare session of the workspace; the row.
fn worker(db: &Db, key: &str, name: &str) -> Result<Session, Error> {
    match read_session(db, key, name)? {
        Some(s) if s.main => Err(Error::refused(format!(
            "{} is the main session of {}, not a worker",
            repr(name),
            repr(key)
        ))),
        Some(s) if s.profile.is_none_or(Profile::is_ticket_session) => Ok(s),
        _ => Err(no_session(key, name)),
    }
}

/// Refused when `name` is the workspace's main session: it is never retired.
pub fn refuse_retiring_main(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    match read_session(db, key, name)? {
        Some(s) if s.main => Err(Error::refused(format!(
            "{} is the main session of {}: it is never retired",
            repr(name),
            repr(key)
        ))),
        _ => Ok(()),
    }
}

/// Refused unless the worker exists.
pub fn assert_session(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    worker(db, key, name).map(drop)
}

/// Refused unless the worker exists and is not retired.
pub fn require_live(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    if worker(db, key, name)?.retired_ts.is_some() {
        return Err(Error::refused(format!("session {} is retired", repr(name))));
    }
    Ok(())
}

/// One worker or bare session with its load; refused unless it exists.
pub fn session_load(db: &Db, key: &str, name: &str, now: f64) -> Result<SessionLoad, Error> {
    assert_session(db, key, name)?;
    list_sessions(
        db,
        key,
        now,
        ListOptions {
            include_retired: true,
            scope: ListScope::Every,
            include_main: false,
        },
    )?
    .into_iter()
    .find(|w| w.session.name == name)
    .ok_or_else(|| {
        Error::internal(format!(
            "session {name} exists but is missing from its own listing"
        ))
    })
}

/// Record or update a session, joined as of its first record (written just before its child starts): omitted fields keep their
/// stored value; clears `retired_ts`. A name another profile
/// holds is refused.
pub fn add_session(db: &Db, key: &str, s: NewSession<'_>, now: f64) -> Result<(), Error> {
    assert_workspace(db, key)?;
    if let Some(have) = read_session(db, key, s.name)?
        && (have.profile != s.profile || have.main != s.main)
    {
        return Err(Error::refused(format!(
            "{} is already a session of {} as {}",
            repr(s.name),
            repr(key),
            have.profile.map_or("a bare session", Profile::name)
        )));
    }
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO sessions (workspace, name, profile, main, pane, home, brief, model, model_effort, model_exact, created_ts, joined_ts)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(workspace, name) DO UPDATE SET pane=COALESCE(excluded.pane, pane), home=COALESCE(excluded.home, home),
               brief=COALESCE(excluded.brief, brief), model=COALESCE(excluded.model, model),
               model_effort=CASE WHEN excluded.model IS NULL THEN model_effort ELSE excluded.model_effort END,
               model_exact=CASE WHEN excluded.model IS NULL THEN model_exact ELSE excluded.model_exact END,
               retired_ts=NULL, node=CASE WHEN retired_ts IS NULL THEN node END",
            rusqlite::params![
                key,
                s.name,
                s.profile.map(Profile::name),
                s.main,
                s.pane,
                s.home,
                s.brief,
                s.model,
                s.model_effort,
                s.model_exact,
                now,
                now
            ],
        )
    })?;
    Ok(())
}

/// The workspace holding a session named `name` other than `key`'s own `name`, compared without case, retired rows
/// included: session names are unique across every workspace and never reused (`swarm::names`), since every omp
/// shares one IRC mesh where a name is a session's only address.
pub fn name_held_elsewhere(
    conn: &rusqlite::Connection,
    key: &str,
    name: &str,
) -> Result<Option<String>, Error> {
    Ok(conn
        .query_row(
            "SELECT workspace FROM sessions WHERE name = ? COLLATE NOCASE AND NOT (workspace = ? AND name = ?)",
            rusqlite::params![name, key, name],
            |r| r.get(0),
        )
        .optional()?)
}

/// A supplied legacy selector, or a separately selected model ID and effort. `effort: None` on an exact ID
/// still preserves the ID even when its last segment ends in a thinking suffix.
#[derive(Clone, Copy)]
pub(crate) enum RecordedModel<'a> {
    Legacy(&'a str),
    Exact {
        model: &'a str,
        effort: Option<&'a str>,
    },
}

impl<'a> From<&'a SessionModel> for RecordedModel<'a> {
    fn from(choice: &'a SessionModel) -> Self {
        Self::Exact {
            model: &choice.model,
            effort: choice.thinking.as_deref(),
        }
    }
}

/// Record `name` as a worker of `key` running on the node named `node` (`overlord node spawn`), in one transaction
/// with its checks, so two spawns of one name never both pass: refused for a name another workspace holds or a case
/// variant of it ([`name_held_elsewhere`]), for a live session of `key` of that name, and for a retired one of another
/// profile. A retired worker of that name comes back on the node. Restore never starts it on this machine
/// ([`node_sessions`]); [`retire_node_session`] ends it.
pub(crate) fn add_node_session(
    db: &Db,
    key: &str,
    name: &str,
    node: &str,
    model: Option<RecordedModel<'_>>,
    now: f64,
) -> Result<(), Error> {
    let (model, effort, exact) = model_columns(model);
    assert_workspace(db, key)?;
    db.tx(|conn| -> Result<(), Error> {
        if let Some(other) = name_held_elsewhere(conn, key, name)? {
            return Err(Error::refused(format!("{name} is a session of {other}")));
        }
        let here: Option<(Option<String>, Option<f64>)> = conn
            .query_row(
                "SELECT profile, retired_ts FROM sessions WHERE workspace=? AND name=?",
                [key, name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match here {
            Some((_, None)) => {
                return Err(Error::refused(format!(
                    "{name} is already a live session of {key}: a node session takes a name no live session holds"
                )));
            }
            Some((profile, Some(_))) if profile.as_deref() != Some(Profile::Worker.name()) => {
                return Err(Error::refused(format!(
                    "{name} was a {} session of {key}: a node session is a worker",
                    profile.as_deref().unwrap_or("bare")
                )));
            }
            Some(_) | None => {}
        }
        conn.execute(
            "INSERT INTO sessions (workspace, name, profile, main, pane, model, model_effort, model_exact, node, created_ts, joined_ts)
             VALUES (?,?,?,0,?,?,?,?,?,?,?)
             ON CONFLICT(workspace, name) DO UPDATE SET pane=excluded.pane, model=excluded.model,
               model_effort=excluded.model_effort, model_exact=excluded.model_exact,
               node=excluded.node, retired_ts=NULL",
            rusqlite::params![
                key,
                name,
                Profile::Worker.name(),
                name,
                model,
                effort,
                exact,
                node,
                now,
                now
            ],
        )?;
        Ok(())
    })
}

/// The live sessions of `key` that run on a node: name → node.
pub fn node_sessions(db: &Db, key: &str) -> Result<BTreeMap<String, String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name, node FROM sessions WHERE workspace=? AND node IS NOT NULL AND retired_ts IS NULL",
    )?;
    let rows = stmt
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    Ok(rows)
}

/// Retire `name` of `key` when it runs on a node: its node stopped it, or its start there failed. Its tokens stop
/// proving it with its membership (`store::tokens::token_owner`). A session of this machine is left alone.
pub fn retire_node_session(db: &Db, key: &str, name: &str, now: f64) -> Result<(), Error> {
    db.tx(|conn| {
        conn.execute(
            "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name=? AND node IS NOT NULL AND retired_ts IS NULL",
            rusqlite::params![now, key, name],
        )
    })?;
    Ok(())
}

/// The live member's route generation fences a stop against a move or a same-name rejoin.
pub(crate) fn node_member_generation(
    db: &Db,
    key: &str,
    name: &str,
    node: &str,
) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT g.id FROM sessions s JOIN session_route_generations g
                ON g.workspace=s.workspace AND g.session=s.name
              WHERE s.workspace=? AND s.name=? AND s.node=? AND s.retired_ts IS NULL",
            [key, name, node],
            |r| r.get(0),
        )
        .optional()?)
}

/// Retire only the admitted CLI stop's current node membership, in its placement transaction.
pub(crate) fn retire_node_session_in(
    conn: &rusqlite::Connection,
    key: &str,
    name: &str,
    node: &str,
    generation: i64,
    now: f64,
) -> Result<(), Error> {
    let retired = conn.execute(
        "UPDATE sessions SET retired_ts=?1
          WHERE workspace=?2 AND name=?3 AND node=?4 AND retired_ts IS NULL
            AND EXISTS (SELECT 1 FROM session_route_generations
                         WHERE workspace=?2 AND session=?3 AND id=?5)",
        rusqlite::params![now, key, name, node, generation],
    )?;
    if retired == 0 {
        return Err(Error::refused(format!(
            "{name}: node membership changed during the stop"
        )));
    }
    Ok(())
}

/// Test fixture: record a worker at `now` and return it with its load.
#[cfg(test)]
pub fn add_worker(db: &Db, key: &str, s: NewSession<'_>, now: f64) -> Result<SessionLoad, Error> {
    add_session(
        db,
        key,
        NewSession {
            profile: Some(Profile::Worker),
            main: false,
            ..s
        },
        now,
    )?;
    session_load(db, key, s.name, now)
}

/// The main session `init_workspace` records with its workspace row: on a recorded workspace whose main session has
/// another name, the main row is renamed in place (same row, new name, `session_file` cleared), as a new main session replaces
/// the old one, and the old name is no longer a session. A worker holding the new name gives it up. Inside
/// `init_workspace`'s transaction. Returns the trains the rename ended, each with the slots it carried
/// ([`crate::merge::train::rename_driver_in`]).
pub fn write_main(
    db: &Db,
    key: &str,
    main: &str,
    pane: Option<&str>,
    home: Option<&str>,
    now: f64,
) -> Result<Vec<(Train, Vec<Slot>)>, Error> {
    let had = recorded_main_name(db, key)?;
    let conn = db.conn();
    // Tickets follow the name, not the row. The assignment change invalidates the old owner's review.
    // Foreign keys are deferred until the main row is renamed or inserted and the worker giving up its name is deleted.
    conn.pragma_update(None, "defer_foreign_keys", true)?;
    let mut ended = Vec::new();
    if let Some(old) = had.as_deref()
        && old != main
    {
        // Asks have no workspace column. Normal launches reserve names globally, but legacy rows can share
        // one across workspaces; in that case we cannot tell whose conversation raised the asks.
        let shared_name: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE name=? AND workspace<>?)",
            [old, key],
            |r| r.get(0),
        )?;
        if !shared_name {
            crate::store::asks::gone_tool_asks(db, old)?;
        }
        rename_session(conn, key, old, main, now)?;
        // One declared train per driver per base: where the new name already declares one, the old name's cannot
        // follow, and no session would drive it under the old name.
        ended = crate::merge::train::rename_driver_in(
            db,
            key,
            old,
            main,
            &format!(
                "the main session {old} became {main}, who already declares a train on this base"
            ),
            now,
        )?;
    }
    if had.as_deref() != Some(main) {
        conn.execute(
            "DELETE FROM sessions WHERE workspace=? AND name=? AND main=0",
            [key, main],
        )?;
    }
    match had {
        Some(_) => {
            conn.execute(
                "UPDATE sessions SET name=?, session_file=CASE WHEN name=? THEN session_file END,
                   pane=COALESCE(?, pane), home=COALESCE(?, home)
                 WHERE workspace=? AND main=1",
                rusqlite::params![main, main, pane, home, key],
            )?;
        }
        None => {
            conn.execute(
                "INSERT INTO sessions (workspace, name, profile, main, pane, home, created_ts)
                 VALUES (?,?,'lead',1,?,?,?)",
                rusqlite::params![key, main, pane, home, now],
            )?;
        }
    }
    Ok(ended)
}

/// Move every row that names the session `from` of `key` to the name `to`, before its own `sessions` row is renamed:
/// the tickets that follow the name rather than the row, the live merge slots, and every token minted for it. Both
/// renamers call this ([`write_main`], [`record_standing`]), so neither can leave a row behind — a name is a session's
/// identity in `client_tokens`, where [`crate::store::tokens::token_owner`] resolves a bearer through it, so a token
/// left on the old name proves nobody and its agent is locked out; and `retire_session_tokens`, which selects by the
/// new name, could never revoke it.
///
/// The tokens move whatever their `revoked_ts` (a revoked row is history of the same session, renamed in place, as an
/// old ticket's is), a `merged` slot keeps who merged it, and a token of another workspace is untouched. On a
/// connection, inside the caller's transaction: the `subjects` foreign key only settles once the `sessions` row is
/// renamed, so this turns `defer_foreign_keys` on (idempotent, reset at the commit) and the caller renames after.
pub fn rename_session(
    conn: &rusqlite::Connection,
    key: &str,
    from: &str,
    to: &str,
    now: f64,
) -> Result<(), Error> {
    conn.pragma_update(None, "defer_foreign_keys", true)?;
    ticket_rename_session(conn, key, from, to, now)?;
    crate::merge::slots::rename_live_slots_session(conn, key, from, to, now)?;
    conn.execute(
        "UPDATE client_tokens SET session=?1 WHERE workspace=?2 AND session=?3",
        rusqlite::params![to, key, from],
    )?;
    Ok(())
}

/// Retire a worker: refused while it holds open tickets, unless `keep_subjects` (the workspace is stopping, so its
/// open tickets stay with the retired worker, open, for the record). Returns it with its load.
pub fn retire_worker(
    db: &Db,
    key: &str,
    name: &str,
    now: f64,
    keep_subjects: bool,
) -> Result<SessionLoad, Error> {
    refuse_retiring_main(db, key, name)?;
    assert_session(db, key, name)?;
    // The tickets it holds are read in the transaction that retires it: a ticket assigned meanwhile waits for it.
    db.tx(|conn| -> Result<usize, Error> {
        let held = ticket_open_slugs_of(conn, key, name)?;
        if !held.is_empty() && !keep_subjects {
            return Err(Error::refused(format!(
                "{name} still holds {}: reassign or close them first",
                held.join(", ")
            )));
        }
        Ok(conn.execute(
            "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name=?",
            rusqlite::params![now, key, name],
        )?)
    })?;
    session_load(db, key, name, now)
}

/// Record the session a standing profile's spawn started: the profile's live row is renamed in
/// place (its timestamps of the previous session cleared, the profile's own columns kept), else a row is written.
/// On a connection, so the spawn writes it with the rows only its profile keeps.
pub fn record_standing(
    conn: &rusqlite::Connection,
    key: &str,
    profile: Profile,
    s: &NewSession<'_>,
    now: f64,
) -> Result<(), Error> {
    // The names the `UPDATE` below renames, and what each held moves with it. The live rows of a standing profile are
    // one (`sessions_standing`), so this is the one name there in practice, and the read takes them all:
    // a profile that index does not cover must not be refused here where the `UPDATE` renamed each.
    let held: Vec<String> = conn
        .prepare(
            "SELECT name FROM sessions WHERE workspace=? AND profile=? AND retired_ts IS NULL",
        )?
        .query_map(rusqlite::params![key, profile.name()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for name in held.iter().filter(|held| held.as_str() != s.name) {
        rename_session(conn, key, name, s.name, now)?;
    }
    let renamed = conn.execute(
        "UPDATE sessions SET name=?, pane=?, home=?, brief=?, model=?, model_effort=?, model_exact=?, session_file=NULL, joined_ts=?,
           last_activity_ts=NULL, gone_ts=NULL
         WHERE workspace=? AND profile=? AND retired_ts IS NULL",
        rusqlite::params![
            s.name,
            s.pane,
            s.home,
            s.brief,
            s.model,
            s.model_effort,
            s.model_exact,
            now,
            key,
            profile.name()
        ],
    )?;
    if renamed == 0 {
        conn.execute(
            "INSERT INTO sessions (workspace, name, profile, main, pane, home, brief, model, model_effort, model_exact, created_ts, joined_ts)
             VALUES (?,?,?,0,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                key,
                s.name,
                profile.name(),
                s.pane,
                s.home,
                s.brief,
                s.model,
                s.model_effort,
                s.model_exact,
                now,
                now
            ],
        )?;
    }
    Ok(())
}

fn set_column(
    db: &Db,
    column: &str,
    key: &str,
    name: &str,
    value: &dyn rusqlite::ToSql,
) -> Result<(), Error> {
    db.conn().execute(
        &format!("UPDATE sessions SET {column}=? WHERE workspace=? AND name=?"),
        rusqlite::params![value, key, name],
    )?;
    Ok(())
}

/// The pane and home a session now runs in.
pub fn move_home(db: &Db, key: &str, name: &str, pane: &str, home: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE sessions SET pane=?, home=? WHERE workspace=? AND name=?",
        rusqlite::params![pane, home, key, name],
    )?;
    Ok(())
}

/// Record the session file a session runs. A main session moved to another one (a new one, a `/clear`) no
/// longer holds the conversation its own questions were put in: the user's answer would reach a main session that never
/// asked, so they are `gone` (`store::asks::gone_tool_asks`).
pub fn set_session_file(db: &Db, key: &str, name: &str, path: Option<&str>) -> Result<(), Error> {
    let write = || {
        let old = read_session(db, key, name)?;
        let recorded = old.as_ref().and_then(|s| s.session_file.as_deref());
        if old.as_ref().is_some_and(|s| s.main) && recorded.is_some() && recorded != path {
            crate::store::asks::gone_tool_asks(db, name)?;
        }
        set_column(db, "session_file", key, name, &path)
    };
    if db.in_transaction() {
        write()
    } else {
        db.tx(|_| write())
    }
}

/// The session `set_session_file` last recorded for that session, or none.
pub fn session_file_of(db: &Db, key: &str, name: &str) -> Result<Option<String>, Error> {
    Ok(read_session(db, key, name)?.and_then(|s| s.session_file))
}

/// The session a session runs now: the one its live pane carries (`live`: pane → session), else the path
/// `set_session_file` recorded when it was dispatched.
pub fn live_session_file_of(
    db: &Db,
    key: &str,
    name: &str,
    live: &std::collections::BTreeMap<String, String>,
) -> Result<Option<String>, Error> {
    let Some(s) = read_session(db, key, name)? else {
        return Ok(None);
    };
    if let Some(session) = s.pane.as_ref().and_then(|pane| live.get(pane).cloned()) {
        return Ok(Some(session));
    }
    Ok(s.session_file)
}

/// `None` gives the session no model of its own: it runs on the workspace's.
pub fn set_model(db: &Db, key: &str, name: &str, model: Option<&str>) -> Result<(), Error> {
    update_model(db, key, name, model.map(RecordedModel::Legacy))
}

/// Store the exact model and its configured effort, without constructing a selector a literal model could shadow.
pub(crate) fn write_model(
    db: &Db,
    key: &str,
    name: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), Error> {
    update_model(
        db,
        key,
        name,
        model.map(|model| RecordedModel::Exact { model, effort }),
    )
}

fn model_columns(model: Option<RecordedModel<'_>>) -> (Option<&str>, Option<&str>, bool) {
    match model {
        None => (None, None, false),
        Some(RecordedModel::Legacy(model)) => (Some(model), None, false),
        Some(RecordedModel::Exact { model, effort }) => (Some(model), effort, true),
    }
}

fn update_model(
    db: &Db,
    key: &str,
    name: &str,
    model: Option<RecordedModel<'_>>,
) -> Result<(), Error> {
    let (model, effort, exact) = model_columns(model);
    db.conn().execute(
        "UPDATE sessions SET model=?, model_effort=?, model_exact=? WHERE workspace=? AND name=?",
        rusqlite::params![model, effort, exact, key, name],
    )?;
    Ok(())
}

/// The model the session's row records, none when it runs the workspace's: what a temporary override may have left
/// behind, read without the listing's clocks.
pub fn recorded_model(db: &Db, key: &str, name: &str) -> Result<Option<String>, Error> {
    Ok(
        read_session(db, key, name)?
            .and_then(|s| s.model_label().map(std::borrow::Cow::into_owned)),
    )
}

pub fn set_brief(db: &Db, key: &str, name: &str, brief: &str) -> Result<(), Error> {
    set_column(db, "brief", key, name, &brief)
}

pub fn set_last_activity(db: &Db, key: &str, name: &str, ts: f64) -> Result<(), Error> {
    set_column(db, "last_activity_ts", key, name, &ts)
}

/// Record one read of a session's pane: absent, its first absent read since a present one stands as `gone_ts`;
/// present, the mark is cleared. Whether the session counts as gone: absent on every read for `GONE_SECONDS`.
pub fn record_pane_read(
    db: &Db,
    key: &str,
    name: &str,
    absent: bool,
    now: f64,
) -> Result<bool, Error> {
    if !absent {
        db.conn().execute(
            "UPDATE sessions SET gone_ts=NULL WHERE workspace=? AND name=? AND gone_ts IS NOT NULL",
            [key, name],
        )?;
        return Ok(false);
    }
    db.conn().execute(
        "UPDATE sessions SET gone_ts=COALESCE(gone_ts, ?) WHERE workspace=? AND name=?",
        rusqlite::params![now, key, name],
    )?;
    pane_gone(db, key, name, true, now)
}

/// Whether a session whose pane reads `absent` now counts as gone, from the mark the reconcile and alert passes
/// record: a reader (the panel's banner, `overlord status`) never starts the clock itself.
pub fn pane_gone(db: &Db, key: &str, name: &str, absent: bool, now: f64) -> Result<bool, Error> {
    if !absent {
        return Ok(false);
    }
    let since = read_session(db, key, name)?.and_then(|s| s.gone_ts);
    Ok(since.is_some_and(|since| now - since >= GONE_SECONDS))
}

/// The Lead's own recorded model and whether its ID is already exact, rather than a legacy selector.
pub(crate) fn main_model(db: &Db, key: &str) -> Result<Option<(SessionModel, bool)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT model, model_effort, model_exact FROM sessions WHERE workspace=? AND main=1",
            [key],
            |r| {
                let model: Option<String> = r.get(0)?;
                let thinking: Option<String> = r.get(1)?;
                let exact = r.get::<_, bool>(2)? || thinking.is_some();
                Ok(model.map(|model| (SessionModel { model, thinking }, exact)))
            },
        )
        .optional()?
        .flatten())
}

/// Whether a session's profile is the orchestrator's: the one name every call check goes through.
pub fn is_orchestrator(profile: &str) -> bool {
    Profile::parse(profile) == Some(Profile::Orchestrator)
}

/// The profile a session of the workspace runs, by its stored name; None for no such session or a bare one.
pub fn profile_name(db: &Db, key: &str, session: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT profile FROM sessions WHERE workspace=?1 AND name=?2",
            rusqlite::params![key, session],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// The workspace's live orchestrator session, if one runs.
pub fn orchestrator_name(db: &Db, key: &str) -> Result<Option<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT name, profile FROM sessions WHERE workspace=?1 AND retired_ts IS NULL AND gone_ts IS NULL
         ORDER BY created_ts DESC",
    )?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .find(|(_, profile)| profile.as_deref().is_some_and(is_orchestrator))
        .map(|(name, _)| name))
}
