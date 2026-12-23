//! The ticket store under the light ticket model (layer 10, design "Ticket model"):
//! a ticket (TS "subject", table `subjects`) has no state, status, progress, role or pipeline. `closed_ts` is its only
//! lifecycle fact: null while open, set once by [`close`] and never cleared, so a closed ticket is never reopened
//! (every session move refuses one). A session's queue is its open tickets ordered by `created_ts`, then slug
//! ([`open_of_session`]); its head is the first.
//!
//! Not ported: the state machine (`setState`, `startSubject`, the claim, `after` and its release), the ship and PR
//! columns (13a's merge tables), the readiness, ETA and progress writers, the role and coordinator columns.

use overlord_core::Error;
use overlord_core::clock::{Clock, SystemClock};
use overlord_core::json::repr;
use overlord_core::levels::{Level, parse_level};
use overlord_core::placement::PlacementInputs;
use overlord_core::state::iso;
use overlord_db::Db;
use overlord_db::ids::next_id;
use rusqlite::{OptionalExtension as _, Row};
use serde::Serialize;
use serde_json::{Value, json};

use super::sessions::require_live;
use super::workspaces::assert_workspace;
use crate::swarm::start::{QueueChange, protect_start_retry};

/// The columns [`TicketRecord`] reads, in its field order.
const COLUMNS: &str = "slug, id, title, body, session, level, repo, worktree, branch, opened_by, created_ts, closed_ts, started_ts, placement, project, follows";

/// The queue order: oldest first, the slug breaking a tie.
const FIFO: &str = "created_ts, slug";

/// The ticket `s` (a `subjects` row under that alias) is open: not closed yet. The one definition of an open ticket for
/// queries that alias `subjects` as `s`.
pub const OPEN_TICKET_SQL: &str = "s.closed_ts IS NULL";

/// The ticket `s` is open and a session holds it.
macro_rules! held_open_ticket_sql {
    () => {
        "s.session IS NOT NULL AND s.closed_ts IS NULL"
    };
}
pub(crate) use held_open_ticket_sql;

/// The ticket `s` is its session's head: no open ticket of the same session (`o`) is older, the slug breaking a tie
/// ([`FIFO`]). The ticket its session runs; the rest wait behind it.
macro_rules! head_ticket_sql {
    () => {
        "NOT EXISTS (SELECT 1 FROM subjects o WHERE o.workspace=s.workspace AND o.session=s.session
                  AND o.closed_ts IS NULL
                  AND (o.created_ts < s.created_ts OR (o.created_ts = s.created_ts AND o.slug < s.slug)))"
    };
}
pub(crate) use head_ticket_sql;

/// [`held_open_ticket_sql!`] as a constant, for `format!`.
pub const HELD_OPEN_TICKET_SQL: &str = held_open_ticket_sql!();
/// [`head_ticket_sql!`] as a constant, for `format!`.
pub const HEAD_TICKET_SQL: &str = head_ticket_sql!();

/// Workspace `key`'s open tickets as `(slug, worktree)`, oldest first ([`FIFO`]).
pub fn open_tickets(db: &Db, key: &str) -> Result<Vec<(String, Option<String>)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT slug, worktree FROM subjects WHERE workspace=? AND closed_ts IS NULL ORDER BY created_ts, slug",
    )?;
    let rows = stmt
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The worktrees open tickets record, in every workspace, each once, as stored (empty ones left out).
pub fn open_worktrees_everywhere(db: &Db) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT worktree FROM subjects WHERE closed_ts IS NULL AND worktree IS NOT NULL AND worktree != ''",
    )?;
    let rows = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Workspace `key`'s newest open ticket whose slug starts with `prefix`, as `(slug, session)`. `prefix` is a `LIKE`
/// pattern's start: `%` and `_` in it match as wildcards.
pub fn newest_open_with_prefix(
    db: &Db,
    key: &str,
    prefix: &str,
) -> Result<Option<(String, Option<String>)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT slug, session FROM subjects WHERE workspace=? AND slug LIKE ? AND closed_ts IS NULL
             ORDER BY created_ts DESC LIMIT 1",
            [key, &format!("{prefix}%")],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// A ticket as every verb prints it: its row and its session's place, in this key order.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct Ticket {
    pub slug: String,
    /// The workspace's id for it (`overlord_db::ids`); the slug stays the key. None for a row from before ids.
    #[schema(required = true)]
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    #[schema(required = true)]
    pub session: Option<String>,
    #[schema(required = true)]
    pub pane: Option<String>,
    #[schema(required = true)]
    pub home: Option<String>,
    #[schema(required = true)]
    pub tab: Option<String>,
    /// The user's criticity level (`NONE` until set): a label, not a status.
    pub level: Level,
    /// The clone it works in (12a's dispatch writes it).
    #[schema(required = true)]
    pub repo: Option<String>,
    #[schema(required = true)]
    pub worktree: Option<String>,
    #[schema(required = true)]
    pub branch: Option<String>,
    #[schema(required = true)]
    pub created: Option<String>,
    /// When it was closed; null while open.
    #[schema(required = true)]
    pub closed: Option<String>,
    /// The key of its project (`store::projects`): a grouping of tickets across repositories; null for none.
    #[schema(required = true)]
    pub project: Option<String>,
    /// The slug of the ticket it continues (`dispatch --follows`); null for none. That ticket may since be deleted.
    #[schema(required = true)]
    pub follows: Option<String>,
    /// What it asked of placement at its dispatch: where its session runs (`dispatch --on`, `--estimate-minutes`,
    /// `--durable`, `--needs`). Absent when it asked nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<PlacementInputs>,
}

/// What deleting a ticket answers: its slug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct TicketRemoved {
    pub removed: String,
}

/// A ticket's row, as the store reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct TicketRecord {
    pub slug: String,
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    pub session: Option<String>,
    pub level: String,
    pub repo: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub opened_by: Option<String>,
    pub created_ts: f64,
    pub closed_ts: Option<f64>,
    /// When it became its session's running ticket after its creation: its start prompt sent
    /// (`swarm::start::mark_started`), the ticket ahead of it gone, or it handed to the session ([`assign`]). None while
    /// it has been its session's running ticket since it was created.
    pub started_ts: Option<f64>,
    /// What it asked of placement; every field empty when it asked nothing (`subjects.placement` null).
    pub placement: PlacementInputs,
    pub project: Option<String>,
    pub follows: Option<String>,
}

impl TicketRecord {
    /// Open: `closed_ts` is null.
    pub fn is_open(&self) -> bool {
        self.closed_ts.is_none()
    }

    /// When it started on its session: [`TicketRecord::started_ts`], else its creation.
    pub fn started(&self) -> f64 {
        self.started_ts.unwrap_or(self.created_ts)
    }

    fn of(r: &Row<'_>) -> rusqlite::Result<TicketRecord> {
        Ok(TicketRecord {
            slug: r.get(0)?,
            id: r.get(1)?,
            title: r.get(2)?,
            body: r.get(3)?,
            session: r.get(4)?,
            level: r.get(5)?,
            repo: r.get(6)?,
            worktree: r.get(7)?,
            branch: r.get(8)?,
            opened_by: r.get(9)?,
            created_ts: r.get(10)?,
            closed_ts: r.get(11)?,
            started_ts: r.get(12)?,
            placement: match r.get::<_, Option<String>>(13)? {
                None => PlacementInputs::default(),
                Some(text) => serde_json::from_str(&text).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        13,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?,
            },
            project: r.get(14)?,
            follows: r.get(15)?,
        })
    }
}

/// What [`add`] records; `title` and `body` default to empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct NewTicket<'a> {
    pub slug: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// The session it is given to: the newest of that session's queue. None waits for the main session to assign it.
    pub session: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub worktree: Option<&'a str>,
    pub branch: Option<&'a str>,
    /// The session whose dispatch opened it.
    pub opened_by: Option<&'a str>,
    /// Its project, created in the ticket's transaction when new (`store::projects::ensure`).
    pub project: Option<crate::store::projects::ProjectPick<'a>>,
    /// The slug of the ticket it continues.
    pub follows: Option<&'a str>,
}

/// What a close leaves: the closed ticket, who closed it and why (`closed by <by>`, or the facts the self-close loop
/// read), and whether it was its holder's head (it had a holder and none of the holder's open tickets sorted before it).
#[derive(Debug, Clone, PartialEq)]
pub struct Closed {
    pub ticket: Ticket,
    pub by: String,
    pub why: String,
    pub was_head: bool,
}

fn no_subject(key: &str, slug: &str) -> Error {
    Error::refused(format!(
        "no subject {} in workspace {}",
        repr(slug),
        repr(key)
    ))
}

fn closed_refusal(slug: &str) -> Error {
    Error::refused(format!(
        "{slug} is closed: a closed ticket never reopens; dispatch a new one"
    ))
}

/// The ticket's row, refused when there is none.
pub fn record_of(db: &Db, key: &str, slug: &str) -> Result<TicketRecord, Error> {
    db.conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM subjects WHERE workspace=? AND slug=?"),
            [key, slug],
            TicketRecord::of,
        )
        .optional()?
        .ok_or_else(|| no_subject(key, slug))
}

/// The b64 id of the ticket `slug` names: what every reader shows; None for a slug no ticket carries, or a ticket from
/// before ids.
pub fn ticket_id_of(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT id FROM subjects WHERE workspace=?1 AND slug=?2",
            rusqlite::params![key, slug],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// A ticket's label: its b64 id, else its slug.
pub fn ticket_label(db: &Db, key: &str, slug: &str) -> Result<String, Error> {
    Ok(ticket_id_of(db, key, slug)?.unwrap_or_else(|| slug.to_owned()))
}

/// Which id column found a row: its current id, or its old id (`old_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdColumn {
    Id,
    OldId,
}

impl IdColumn {
    pub const fn name(self) -> &'static str {
        match self {
            IdColumn::Id => "id",
            IdColumn::OldId => "old_id",
        }
    }
}

/// Look `given` up as a new id first, then as an old id: the first column `find` finds something under wins. None when
/// neither does. The one place the new-then-old order of id lookups lives.
pub fn by_new_then_old_id<T>(
    mut find: impl FnMut(IdColumn) -> Result<Option<T>, Error>,
) -> Result<Option<(T, IdColumn)>, Error> {
    for column in [IdColumn::Id, IdColumn::OldId] {
        if let Some(found) = find(column)? {
            return Ok(Some((found, column)));
        }
    }
    Ok(None)
}

/// The slug of the ticket `id` names (new id, else old id); refused when none does.
pub fn ticket_slug_of(db: &Db, key: &str, id: &str) -> Result<String, Error> {
    let found = by_new_then_old_id(|column| {
        Ok(db
            .conn()
            .query_row(
                &format!(
                    "SELECT slug FROM subjects WHERE workspace=?1 AND {}=?2",
                    column.name()
                ),
                rusqlite::params![key, id],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    })?;
    match found {
        Some((slug, IdColumn::Id)) => Ok(slug),
        Some((slug, IdColumn::OldId)) => {
            tracing::info!("{id} is the old id of {}", ticket_label(db, key, &slug)?);
            Ok(slug)
        }
        None => {
            let word_ticket = crate::vocab::word(
                &crate::vocab::vocabulary(db, key)?,
                crate::vocab::TermId::Ticket,
                crate::vocab::Say::ONE,
            );
            let near =
                overlord_db::ids::near_ids(db, overlord_db::ids::NearTable::Subjects, key, id)?;
            Err(Error::refused(format!(
                "no {word_ticket} {} in workspace {}{}",
                repr(id),
                repr(key),
                overlord_core::ids::did_you_mean(&near),
            )))
        }
    }
}

/// The session a ticket is assigned to; None when unassigned.
pub fn ticket_session_of(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT session FROM subjects WHERE workspace=?1 AND slug=?2",
            rusqlite::params![key, slug],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether `session` holds the ticket: the session it is assigned to.
pub fn ticket_held_by(db: &Db, key: &str, slug: &str, session: &str) -> Result<bool, Error> {
    Ok(ticket_session_of(db, key, slug)?.as_deref() == Some(session))
}

/// Whether `session` holds an open ticket other than `slug`.
pub fn holds_other_open_ticket(
    db: &Db,
    key: &str,
    session: &str,
    slug: &str,
) -> Result<bool, Error> {
    let held: Option<String> = db
        .conn()
        .query_row(
            "SELECT slug FROM subjects WHERE workspace=? AND slug != ? AND session=? AND closed_ts IS NULL LIMIT 1",
            [key, slug, session],
            |r| r.get(0),
        )
        .optional()?;
    Ok(held.is_some())
}

/// What `session`'s tickets weigh in its load.
#[derive(Debug, Clone, PartialEq)]
pub struct TicketLoad {
    /// How many of its tickets are open.
    pub open: i64,
    /// Its open tickets' slugs in queue order, space-separated; None when it holds none.
    pub open_slugs: Option<String>,
    /// The latest close of its tickets (a creation, for one never closed); None when it never held one.
    pub last_ts: Option<f64>,
}

/// The [`TicketLoad`] of `session`.
pub fn ticket_load_of(db: &Db, key: &str, session: &str) -> Result<TicketLoad, Error> {
    Ok(db
        .conn()
        .prepare_cached(
            "SELECT COUNT(*) FILTER (WHERE closed_ts IS NULL),
                    group_concat(slug, ' ' ORDER BY created_ts, slug) FILTER (WHERE closed_ts IS NULL),
                    MAX(COALESCE(closed_ts, created_ts))
               FROM subjects WHERE workspace=? AND session=?",
        )?
        .query_row([key, session], |r| {
            Ok(TicketLoad {
                open: r.get(0)?,
                open_slugs: r.get(1)?,
                last_ts: r.get(2)?,
            })
        })?)
}

/// The slugs of the open tickets `session` holds, on `conn`: inside the caller's transaction.
pub fn ticket_open_slugs_of(
    conn: &rusqlite::Connection,
    key: &str,
    session: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT slug FROM subjects WHERE workspace=? AND session=? AND closed_ts IS NULL",
    )?;
    stmt.query_map([key, session], |row| row.get::<_, String>(0))?
        .collect()
}

/// Move every ticket session `from` holds, open or closed, to session `to`, on `conn`: inside the caller's transaction.
pub fn ticket_rename_session(
    conn: &rusqlite::Connection,
    key: &str,
    from: &str,
    to: &str,
    now: f64,
) -> Result<(), Error> {
    let combining: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM subjects WHERE workspace=? AND session=? AND closed_ts IS NULL)",
        [key, to],
        |row| row.get(0),
    )?;
    let moved = if combining {
        ticket_open_slugs_of(conn, key, from)?.into_iter().collect()
    } else {
        std::collections::HashSet::new()
    };
    conn.execute(
        "UPDATE subjects SET session=?1 WHERE workspace=?2 AND session=?3",
        rusqlite::params![to, key, from],
    )?;
    if !moved.is_empty() {
        super::task_deps::check_combined_queue(conn, key, to, &moved)?;
        protect_start_retry(conn, key, QueueChange::Combined(to), now)?;
    }
    Ok(())
}

/// The pull request of a ticket: its `owner/name` and number, its newest link's (`store::task_links::primary_pr`);
/// None while it has none.
pub fn ticket_pr_of(db: &Db, key: &str, slug: &str) -> Result<Option<(String, i64)>, Error> {
    super::task_links::primary_pr(db, key, slug)
}

type Place = (Option<String>, Option<String>, Option<String>);

/// The ticket as verbs print it: the row with its session's pane, home and tab.
fn ticket_of(db: &Db, key: &str, record: TicketRecord) -> Result<Ticket, Error> {
    let place: Place = match &record.session {
        Some(session) => db
            .conn()
            .query_row(
                "SELECT pane, home, NULL FROM sessions WHERE workspace=? AND name=?",
                [key, session.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .unwrap_or_default(),
        None => (None, None, None),
    };
    Ok(Ticket {
        created: iso(Some(record.created_ts)),
        closed: iso(record.closed_ts),
        slug: record.slug,
        id: record.id,
        title: record.title,
        body: record.body,
        session: record.session,
        pane: place.0,
        home: place.1,
        tab: place.2,
        level: parse_level(&record.level)?,
        repo: record.repo,
        worktree: record.worktree,
        branch: record.branch,
        project: record.project,
        follows: record.follows,
        placement: Some(record.placement).filter(|p| !p.is_empty()),
    })
}

/// One ticket, refused when there is none.
pub fn get(db: &Db, key: &str, slug: &str) -> Result<Ticket, Error> {
    let record = record_of(db, key, slug)?;
    ticket_of(db, key, record)
}

fn tickets_where(
    db: &Db,
    key: &str,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Ticket>, Error> {
    let mut stmt = db
        .conn()
        .prepare(&format!("SELECT {COLUMNS} FROM subjects {sql}"))?;
    let rows = stmt
        .query_map(params, TicketRecord::of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|record| ticket_of(db, key, record))
        .collect()
}

/// Every ticket of the workspace: the open ones in queue order (`created_ts`, slug), then the closed ones by close.
pub fn list(db: &Db, key: &str) -> Result<Vec<Ticket>, Error> {
    assert_workspace(db, key)?;
    tickets_where(
        db,
        key,
        "WHERE workspace=? ORDER BY closed_ts IS NOT NULL, COALESCE(closed_ts, created_ts), slug",
        &[&key],
    )
}

/// A session's queue: its open tickets, oldest first (`created_ts`, then slug). The first is its head.
pub fn open_of_session(db: &Db, key: &str, session: &str) -> Result<Vec<Ticket>, Error> {
    tickets_where(
        db,
        key,
        &format!("WHERE workspace=? AND session=? AND closed_ts IS NULL ORDER BY {FIFO}"),
        &[&key, &session],
    )
}

/// This assignment must close the ticket itself: a Main handoff notice is not proof the holder handled it.
pub(crate) fn require_handoff_close(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE ticket_assignments SET handoff_close_epoch=epoch WHERE workspace=?1 AND slug=?2
           AND EXISTS (SELECT 1 FROM subjects WHERE workspace=?1 AND slug=?2 AND closed_ts IS NULL AND session IS NOT NULL)",
        (key, slug),
    )?;
    Ok(())
}

pub(crate) fn needs_handoff_close(db: &Db, key: &str, slug: &str) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_assignments WHERE workspace=?1 AND slug=?2 AND handoff_close_epoch=epoch)",
        (key, slug),
        |row| row.get(0),
    )?)
}

/// Whether the ticket is its holder's head: open, held, and no open ticket of its session sorts before it.
pub fn is_head(db: &Db, key: &str, slug: &str) -> Result<bool, Error> {
    let record = record_of(db, key, slug)?;
    let Some(session) = record.session.as_deref().filter(|_| record.is_open()) else {
        return Ok(false);
    };
    let before: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM subjects WHERE workspace=?1 AND session=?2 AND closed_ts IS NULL
           AND (created_ts < ?3 OR (created_ts = ?3 AND slug < ?4))",
        rusqlite::params![key, session, record.created_ts, slug],
        |row| row.get(0),
    )?;
    Ok(before == 0)
}

/// `session`'s head (its running ticket) starts at `now`: the one ahead of it went, or it was just handed over.
fn stamp_head(db: &Db, key: &str, session: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE subjects SET started_ts=?1
          WHERE workspace=?2 AND slug=(SELECT slug FROM subjects
                                        WHERE workspace=?2 AND session=?3 AND closed_ts IS NULL
                                        ORDER BY created_ts, slug LIMIT 1)",
        rusqlite::params![now, key, session],
    )?;
    Ok(())
}

/// Take `slug` off its session: the session's next ticket becomes its head when `slug` was.
fn leave_session(db: &Db, key: &str, record: &TicketRecord, now: f64) -> Result<(), Error> {
    let Some(session) = record.session.as_deref() else {
        return Ok(());
    };
    let was_head = is_head(db, key, &record.slug)?;
    db.conn().execute(
        "UPDATE subjects SET session=NULL WHERE workspace=? AND slug=? AND closed_ts IS NULL",
        [key, record.slug.as_str()],
    )?;
    if was_head {
        stamp_head(db, key, session, now)?;
    }
    Ok(())
}

/// A new ticket, open. With a session (live, not retired) it joins that session's queue as its newest; without one it
/// waits for the main session to assign it. Takes the workspace's next id.
pub fn add(db: &Db, key: &str, ticket: &NewTicket<'_>, now: f64) -> Result<Ticket, Error> {
    let (ticket, ()) = add_with(db, key, ticket, now, |_| Ok(()))?;
    Ok(ticket)
}

/// Record what ticket `slug` asked of placement, in its dispatch's transaction; nothing asked leaves the column null.
pub fn record_placement(
    conn: &rusqlite::Connection,
    key: &str,
    slug: &str,
    placement: &PlacementInputs,
) -> Result<(), Error> {
    if placement.is_empty() {
        return Ok(());
    }
    conn.execute(
        "UPDATE subjects SET placement=? WHERE workspace=? AND slug=?",
        rusqlite::params![serde_json::to_string(placement)?, key, slug],
    )?;
    Ok(())
}

/// [`add`], with `also` run before the ticket is read back, in the same transaction. Both results are returned only
/// after commit; a failed readback rolls back the insert and everything `also` wrote.
pub fn add_with<T>(
    db: &Db,
    key: &str,
    ticket: &NewTicket<'_>,
    now: f64,
    also: impl FnOnce(&rusqlite::Connection) -> Result<T, Error>,
) -> Result<(Ticket, T), Error> {
    let session = ticket.session.filter(|a| !a.is_empty());
    db.tx(|conn| {
        assert_workspace(db, key)?;
        if let Some(session) = session {
            require_live(db, key, session)?;
        }
        let exists = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM subjects WHERE workspace=? AND slug=?)",
            [key, ticket.slug],
            |row| row.get::<_, bool>(0),
        )?;
        if exists {
            return Err(Error::refused(format!(
                "subject {} already exists in workspace {}",
                repr(ticket.slug),
                repr(key)
            )));
        }
        let id = next_id(db, key)?;
        if let Some(project) = ticket.project {
            crate::store::projects::ensure(conn, key, project, now)?;
        }
        conn.execute(
            "INSERT INTO subjects (workspace, slug, id, title, body, session, repo, worktree, branch,
               opened_by, created_ts, project, follows) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                key,
                ticket.slug,
                id,
                ticket.title,
                ticket.body,
                session,
                ticket.repo,
                ticket.worktree.filter(|w| !w.is_empty()),
                ticket.branch,
                ticket.opened_by,
                now,
                ticket.project.map(|p| p.key),
                ticket.follows
            ],
        )?;
        let mut made = overlord_core::ticket_history::NewEntry::new(
            now,
            overlord_core::ticket_history::Kind::Created,
            overlord_core::ticket_history::Tier::Milestone,
            "Task created.",
            "created",
        );
        if let Some(by) = ticket.opened_by.filter(|by| !by.is_empty()) {
            made = made.by(by);
        }
        crate::store::history::append(conn, key, ticket.slug, &made)?;
        let extra = also(conn)?;
        if session.is_some() {
            super::task_deps::check_new_assignment(conn, key, ticket.slug)?;
            protect_start_retry(conn, key, QueueChange::NewPeer(ticket.slug), now)?;
        }
        Ok((get(db, key, ticket.slug)?, extra))
    })
}

/// The open ticket, refused when it is closed.
fn open_record(db: &Db, key: &str, slug: &str) -> Result<TicketRecord, Error> {
    let record = record_of(db, key, slug)?;
    if !record.is_open() {
        return Err(closed_refusal(slug));
    }
    Ok(record)
}

/// What [`assign`] did: the ticket as it now reads, and the live merge slots that followed it to the new session.
#[derive(Debug, Clone, PartialEq)]
pub struct Assigned {
    pub ticket: Ticket,
    pub moved_slots: Vec<crate::merge::slots::MovedSlot>,
}

/// Give an open ticket to a live session; a head it leaves or becomes starts at `now`. Its live merge slots move with
/// it in the same transaction ([`crate::merge::slots::move_live_slots`]), also when it already is that session's (a slot
/// left on another session is put back); nothing is sent.
pub fn assign(db: &Db, key: &str, slug: &str, session: &str, now: f64) -> Result<Assigned, Error> {
    assign_with(db, key, slug, session, now, |_, _| Ok(()))
}

/// Commit reassignment, slot transfer and the new pending brief as one checked queue change.
pub(crate) fn assign_with(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    now: f64,
    queue_start: impl FnOnce(
        &rusqlite::Connection,
        &[crate::merge::slots::MovedSlot],
    ) -> Result<(), Error>,
) -> Result<Assigned, Error> {
    db.atomically(|| {
        let record = open_record(db, key, slug)?;
        require_live(db, key, session)?;
        let changed = record.session.as_deref() != Some(session);
        if changed {
            move_assignment(db, key, &record, session, now)?;
        }
        let moved_slots = crate::merge::slots::move_live_slots(db, key, slug, session, now)?;
        if changed {
            let conn = db.conn();
            queue_start(conn, &moved_slots)?;
            super::task_deps::check_new_assignment(conn, key, slug)?;
            protect_start_retry(conn, key, QueueChange::NewPeer(slug), now)?;
        }
        Ok(Assigned {
            ticket: get(db, key, slug)?,
            moved_slots,
        })
    })
}

/// Rehearse the final queue facts on a rollback-only transaction, before touching the old holder.
/// The real assignment checks them again after the host call, in the transaction that commits.
pub(crate) fn preview_queued_assignment(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    now: f64,
) -> Result<(), Error> {
    require_live(db, key, session)?;
    let conn = db.conn();
    conn.execute(
        "UPDATE subjects SET session=?1, pending_brief='' WHERE workspace=?2 AND slug=?3",
        rusqlite::params![session, key, slug],
    )?;
    super::task_deps::check_new_assignment(conn, key, slug)?;
    protect_start_retry(conn, key, QueueChange::NewPeer(slug), now)
}

fn move_assignment(
    db: &Db,
    key: &str,
    record: &TicketRecord,
    session: &str,
    now: f64,
) -> Result<(), Error> {
    let slug = record.slug.as_str();
    leave_session(db, key, record, now)?;
    db.conn().execute(
        "UPDATE subjects SET session=?
              WHERE workspace=? AND slug=? AND closed_ts IS NULL",
        rusqlite::params![session, key, slug],
    )?;
    let (text, kind) = match record.session.as_deref() {
        Some(from) => (
            format!("Reassigned from {from} to {session}."),
            overlord_core::ticket_history::Kind::Reassigned,
        ),
        None => (
            format!("Assigned to {session}."),
            overlord_core::ticket_history::Kind::Dispatched,
        ),
    };
    crate::store::history::append(
        db.conn(),
        key,
        slug,
        &overlord_core::ticket_history::NewEntry::new(
            now,
            kind,
            overlord_core::ticket_history::Tier::Milestone,
            &text,
            format!("assign:{now}:{session}"),
        ),
    )?;
    if is_head(db, key, slug)? {
        stamp_head(db, key, session, now)?;
    }
    Ok(())
}

/// Hand an open ticket back: its session cleared, still open (TS `deallocateSubject`).
pub fn unassign(db: &Db, key: &str, slug: &str, now: f64) -> Result<Ticket, Error> {
    let record = open_record(db, key, slug)?;
    db.atomically(|| -> Result<_, Error> {
        leave_session(db, key, &record, now)?;
        if let Some(from) = record.session.as_deref() {
            crate::store::history::append(
                db.conn(),
                key,
                slug,
                &overlord_core::ticket_history::NewEntry::new(
                    now,
                    overlord_core::ticket_history::Kind::Reassigned,
                    overlord_core::ticket_history::Tier::Milestone,
                    &format!("Taken off {from}; waiting for a session."),
                    format!("unassign:{now}"),
                ),
            )?;
        }
        Ok(())
    })?;
    // The watcher has no one to watch; a later assign re-arms it.
    crate::watcher::store::pause(db, key, slug)?;
    get(db, key, slug)
}

/// Close an open ticket for good: `closed_ts` set once, never cleared. Refused on a closed one. `why` is what the
/// close records (`subject close`: `closed by <by>`; 13a's loop: the facts it read); no notice is mailed. Joins the
/// caller's transaction when one is open.
pub fn close(
    db: &Db,
    key: &str,
    slug: &str,
    by: &str,
    why: &str,
    now: f64,
) -> Result<Closed, Error> {
    let record = record_of(db, key, slug)?;
    if !record.is_open() {
        return Err(Error::refused(format!(
            "{slug} is already closed: a closed ticket never reopens; dispatch a new one"
        )));
    }
    let write = || -> Result<bool, Error> {
        let was_head = is_head(db, key, slug)?;
        let changed = db.conn().execute(
            "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug=? AND closed_ts IS NULL",
            rusqlite::params![now, key, slug],
        )?;
        // A closed ticket's watcher stops, and its state becomes the close's: no mid-turn reading outlives it.
        crate::watcher::store::pause(db, key, slug)?;
        crate::watcher::store::finalize(db, key, slug, by, now)?;
        if changed != 1 {
            return Err(Error::refused(format!(
                "{slug} is already closed: a closed ticket never reopens; dispatch a new one"
            )));
        }
        let mut closed = overlord_core::ticket_history::NewEntry::new(
            now,
            overlord_core::ticket_history::Kind::Closed,
            overlord_core::ticket_history::Tier::Milestone,
            &format!("Closed by {by}."),
            "closed",
        );
        if why != format!("closed by {by}") {
            closed = closed.detail(why);
        }
        crate::store::history::append(db.conn(), key, slug, &closed)?;
        crate::store::asks::gone_ticket_asks(db, key, slug)?;
        if let Some(session) = record.session.as_deref().filter(|_| was_head) {
            stamp_head(db, key, session, now)?;
        }
        Ok(was_head)
    };
    // Joins the caller's transaction (`subject close --note` records the note in the same one).
    let was_head = db.atomically(write)?;
    Ok(Closed {
        ticket: get(db, key, slug)?,
        by: by.to_owned(),
        why: why.to_owned(),
        was_head,
    })
}

/// Delete a ticket after its merge slots depart.
///
/// # Errors
/// Refuses deletion while a session holds the open ticket or a merged train still needs its slot to settle carriages.
pub fn remove(db: &Db, key: &str, slug: &str) -> Result<Value, Error> {
    remove_at(db, key, slug, SystemClock.now())
}

/// Delete as [`remove`] using the caller's clock for the slot and train transitions.
pub(crate) fn remove_at(db: &Db, key: &str, slug: &str, now: f64) -> Result<Value, Error> {
    db.tx(|_| {
        let record = record_of(db, key, slug)?;
        if let Some(session) = record.session.as_deref().filter(|_| record.is_open()) {
            return Err(Error::refused(format!(
                "{slug} is {session}'s open ticket: deallocate or close it first"
            )));
        }
        delete_ticket_rows(db, key, slug, now)?;
        Ok(json!({ "removed": slug }))
    })
}

/// Every row a deleted ticket leaves: its `subjects` row, its history, its watcher, and the six tables that name its
/// slug (`subject_notes`, `subject_alerts`, `idle_watches`, `blockers`, `merge_slot`, `task_links`; each carries
/// `FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE`, and this deletes them
/// explicitly so the behaviour does not depend on `PRAGMA foreign_keys`). A slug is free again once its row is gone,
/// so a history that outlived it would read as the next ticket of that slug's own (and its fixed-source "created" and
/// "closed" entries would shadow the new ones), and a note, a card or a slot that outlived it would read as the next
/// ticket's. Every delete of a ticket goes through here.
fn delete_ticket_rows(db: &Db, key: &str, slug: &str, now: f64) -> Result<(), Error> {
    use crate::merge::{ecluse, slots, train};

    // Keep the label's PR address, then depart while every carriage and its hold still exist.
    ecluse::preserve_label_prs_before_delete_in(db, key, slug, now)?;
    let slot_nos = db
        .conn()
        .prepare("SELECT slot_no FROM merge_slot WHERE workspace=?1 AND slug=?2 ORDER BY slot_no")?
        .query_map([key, slug], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let why = "its ticket was deleted";
    for slot_no in slot_nos {
        let slot = slots::slot_of_no(db, key, slot_no)?.ok_or_else(|| {
            Error::internal(format!(
                "slot #{slot_no} disappeared during ticket deletion"
            ))
        })?;
        match slot.state {
            slots::SlotState::Cancelled => {
                train::leave_train_in(db, key, slot_no, now)?;
                train::dissolve_in(db, key, &slot, why, now)?;
            }
            slots::SlotState::Merged => {
                if let Some(output) = train::train_of_slot_no(db, key, slot_no)? {
                    if !train::members_of_train(db, key, output.id)?.is_empty() {
                        return Err(Error::refused(format!(
                            "slot #{slot_no} is a merged train still settling its carriages; wait for settlement before deleting its ticket"
                        )));
                    }
                    train::merged_in(db, key, &slot, now)?;
                }
                if let Some(parent) = train::carrying_slot(db, key, slot_no)?
                    && let Some(member) = train::members_of_train(db, key, parent.id)?
                        .into_iter()
                        .find(|m| m.slot_no == slot_no)
                {
                    train::end_member(db, key, &member, "merged", now)?;
                }
            }
            slots::SlotState::Ordered
            | slots::SlotState::Preparing
            | slots::SlotState::Ready
            | slots::SlotState::Called
            | slots::SlotState::Expired => {
                slots::cancel(db, key, slot_no, Some(why), now)?;
            }
        }
    }

    crate::store::asks::gone_ticket_handoffs(db, key, slug)?;
    for table in [
        "subject_notes",
        "subject_alerts",
        "idle_watches",
        "blockers",
        "merge_slot",
        "task_links",
        "subjects",
        "ticket_history",
    ] {
        db.conn().execute(
            &format!("DELETE FROM {table} WHERE workspace=? AND slug=?"),
            [key, slug],
        )?;
    }
    crate::watcher::store::forget(db, key, slug)
}

/// Delete a ticket, taking it off its session first when an open one is held: its session cleared exactly as
/// [`unassign`] clears it, then the row removed, in one transaction. The web's "Delete now" is the do-what-I-mean
/// surface whose confirm warns first; `subject rm` keeps [`remove`]'s open-ticket guard.
/// A merged train still settling its carriages cannot be deleted yet.
pub fn remove_deallocating(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
) -> Result<TicketRemoved, Error> {
    db.tx(|_| {
        let record = record_of(db, key, slug)?;
        if record.is_open() {
            leave_session(db, key, &record, now)?;
        }
        delete_ticket_rows(db, key, slug, now)?;
        Ok(TicketRemoved {
            removed: slug.to_owned(),
        })
    })
}

/// The longest ticket title `dispatch` and `subject set-title` accept: three lines in the Task column are unreadable.
pub const TITLE_MAX: usize = 60;

/// A ticket title that fits the Task column, or a refusal naming the limit and where the detail goes.
pub fn checked_title(title: &str) -> Result<&str, Error> {
    let length = title.chars().count();
    if length > TITLE_MAX {
        return Err(Error::refused(format!(
            "--title is {length} characters, the limit is {TITLE_MAX} (aim for 40): name the thing in a few words and move the detail to the body"
        )));
    }
    Ok(title)
}

/// Rename a ticket: the short sentence the panel and its start prompt show.
pub fn set_title(db: &Db, key: &str, slug: &str, title: &str) -> Result<Ticket, Error> {
    record_of(db, key, slug)?;
    db.conn().execute(
        "UPDATE subjects SET title=? WHERE workspace=? AND slug=?",
        [title, key, slug],
    )?;
    get(db, key, slug)
}

/// The user's criticity level on a ticket.
pub fn set_level(db: &Db, key: &str, slug: &str, level: Level) -> Result<Ticket, Error> {
    record_of(db, key, slug)?;
    db.conn().execute(
        "UPDATE subjects SET level=? WHERE workspace=? AND slug=?",
        [level.as_str(), key, slug],
    )?;
    get(db, key, slug)
}
