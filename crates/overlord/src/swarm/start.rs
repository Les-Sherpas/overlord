//! Starting a ticket: its agent's session is moved into the ticket's worktree (the agent's `/move`, through
//! `SessionHost::move_session`), then prompted with the ticket ([`start_prompt`]). Overlord types that prompt itself.
//!
//! A dispatch starts the ticket at once when its session is idle and between tickets. Otherwise the ticket's text waits
//! in `subjects.pending_brief`, and [`settle_sessions`] (the supervisor's minute pass) starts it once the ticket is its
//! session's running one and the session is idle. The same pass moves an idle session holding no open ticket back to
//! its own directory, so a closed ticket's worktree, removed later, never becomes a dead cwd. A session on a node is
//! never moved: it started in its ticket's replica on that node, and stays there.

use std::path::Path;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_core::physical_path::physical_path;
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _, named_params};

use super::panes::session_dir;
use crate::locks::lock;
use crate::session_host::SessionHost;
use crate::store::sessions::{ListOptions, list_sessions};
use crate::store::task_deps::prevents_start_sql;
#[cfg(test)]
use crate::store::tickets::ticket_session_of;

/// The text that starts a ticket: its line, then the ticket as sent.
pub fn start_prompt(slug: &str, title: &str, body: &str) -> String {
    format!("[{slug}] {title}\n\nThis is ticket `{slug}`:\n\n{body}")
}

/// A start marker older than this is a crash's leftover.
const STARTING_FOR: f64 = 300.0;

// TEXT slugs and 16-byte dispatch markers protect pre-start host moves. An exact claim marker
// protects retry instead: consuming the brief already keeps a second start off the session.
macro_rules! move_marker_sql {
    () => {
        "(typeof(slug)='text' OR length(slug)=16)"
    };
}
macro_rules! claim_marker_sql {
    () => {
        "CAST(printf('start-claim:%020d:%020d:%020d', a.incarnation, a.epoch, a.start_revision) AS BLOB)"
    };
}

/// Seed a legacy pre-start move marker.
#[cfg(test)]
pub fn mark_starting(db: &Db, key: &str, session: &str, slug: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO starting_tickets (project, session, slug, ts) VALUES (?, ?, ?, ?)
         ON CONFLICT (project, session, slug) DO UPDATE SET ts=excluded.ts",
        rusqlite::params![key, session, slug, now],
    )?;
    Ok(())
}

/// Remove a legacy move marker seeded by a test.
#[cfg(test)]
pub fn clear_starting(db: &Db, key: &str, session: &str, slug: &str) -> Result<(), Error> {
    clear_marker(db.conn(), key, session, slug)
}

fn clear_marker(
    conn: &Connection,
    key: &str,
    session: &str,
    marker: impl rusqlite::ToSql,
) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM starting_tickets WHERE project=? AND session=? AND slug=?",
        rusqlite::params![key, session, marker],
    )?;
    Ok(())
}

/// Keep the scheduler off the session during pre-record moves. The marker expires like a reassignment's,
/// but concurrent attempts own different rows. The BLOB key cannot alias a legacy TEXT slug.
#[derive(Debug)]
pub(super) struct DispatchMarker<'a> {
    key: &'a str,
    session: &'a str,
    marker: Vec<u8>,
}

impl<'a> DispatchMarker<'a> {
    pub(super) fn insert(db: &Db, key: &'a str, session: &'a str, now: f64) -> Result<Self, Error> {
        let marker = db.conn().query_row(
            "INSERT INTO starting_tickets (project, session, slug, ts)
             VALUES (?, ?, randomblob(16), ?) RETURNING slug",
            rusqlite::params![key, session, now],
            |r| r.get(0),
        )?;
        Ok(Self {
            key,
            session,
            marker,
        })
    }

    pub(super) fn clear(&self, conn: &Connection) -> Result<(), Error> {
        clear_marker(conn, self.key, self.session, &self.marker)
    }
}

/// Seed a pending start in tests that do not exercise dispatch or reassignment.
#[cfg(test)]
pub fn set_pending(db: &Db, key: &str, slug: &str, prompt: &str) -> Result<(), Error> {
    write_pending(db.conn(), key, slug, prompt)
}

pub(super) fn write_pending(
    conn: &Connection,
    key: &str,
    slug: &str,
    prompt: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE subjects SET pending_brief=? WHERE workspace=? AND slug=?",
        rusqlite::params![prompt, key, slug],
    )?;
    Ok(())
}

/// Seed a start checkpoint and its history for tests that do not exercise periodic admission.
#[cfg(test)]
pub fn mark_started(db: &Db, key: &str, slug: &str, now: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "UPDATE subjects SET pending_brief=NULL, started_ts=? WHERE workspace=? AND slug=?",
            rusqlite::params![now, key, slug],
        )?;
        let session = ticket_session_of(db, key, slug)?;
        started_history(
            db.conn(),
            key,
            slug,
            session.as_deref(),
            now,
            format!("started:{now}"),
        )
    })
}

fn started_history(
    conn: &Connection,
    key: &str,
    slug: &str,
    session: Option<&str>,
    now: f64,
    source: String,
) -> Result<(), Error> {
    crate::store::history::append(
        conn,
        key,
        slug,
        &overlord_core::ticket_history::NewEntry::new(
            now,
            overlord_core::ticket_history::Kind::Dispatched,
            overlord_core::ticket_history::Tier::Routine,
            &session.map_or_else(
                || "Started.".to_owned(),
                |session| format!("Started by {session}."),
            ),
            source,
        ),
    )
}

/// The prompt waiting to start `slug`, if any.
#[cfg(test)]
pub fn pending(db: &Db, key: &str, slug: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT pending_brief FROM subjects WHERE workspace=? AND slug=?",
            [key, slug],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Whether `cwd` (as the host reports it) is `dir`, links resolved. An unknown cwd is not.
pub fn is_at(cwd: Option<&str>, dir: &str) -> bool {
    cwd.is_some_and(|c| physical_path(Path::new(c)) == physical_path(Path::new(dir)))
}

/// Whether the host reports that it did not send the prompt, so the start may be tried again. With
/// [`Error::Unanswered`] the prompt may already have taken effect, even if the child has since exited.
pub fn undelivered(e: &Error) -> bool {
    !matches!(e, Error::Unanswered(_))
}

/// Why [`start_ticket`] failed: before the prompt (nothing sent) or at it.
#[derive(Debug)]
pub enum StartError {
    Unsent(Error),
    Prompt(Error),
}

/// Start a ticket on the settled session of `pane`: a fresh session (best effort: a vetoing session keeps its own), the
/// move into `dir` (none for a session on a node, which runs in its replica), then `prompt`.
pub async fn start_ticket(
    host: &dyn SessionHost,
    pane: &str,
    dir: Option<&str>,
    prompt: &str,
) -> Result<(), StartError> {
    if let Err(e) = host.fresh_session(pane).await {
        tracing::info!("start: {pane}: fresh session kept: {}", e.message());
    }
    if let Some(dir) = dir {
        host.move_session(pane, dir)
            .await
            .map_err(StartError::Unsent)?;
    }
    host.prompt(pane, prompt).await.map_err(StartError::Prompt)
}

/// Whether `session` has a live pre-start move marker. The pass leaves such a session where it is.
pub fn starting(db: &Db, key: &str, session: &str, now: f64) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            concat!(
                "SELECT 1 FROM starting_tickets WHERE project=? AND session=? AND ts > ? AND ",
                move_marker_sql!(),
                " LIMIT 1"
            ),
            rusqlite::params![key, session, now - STARTING_FOR],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// One step [`settle_sessions`] took, as its log and the pass's outcome name it.
fn did(session: &str, what: &str) -> String {
    format!("{session} {what}")
}

/// For each idle session, start its pending head or keep its running ticket in its worktree. Leave sessions
/// with running out-of-order work or an in-flight dispatch move alone. Move sessions without tickets home.
pub async fn settle_sessions(
    host: &dyn SessionHost,
    db: &Mutex<Db>,
    key: &str,
    state: &Path,
    clock: &dyn Clock,
) -> Result<Vec<String>, Error> {
    let sessions = list_sessions(&lock(db), key, clock.now(), ListOptions::default())?;
    let mut done = Vec::new();
    for session in sessions {
        let Some(pane) = session.pane.as_deref() else {
            continue;
        };
        let Ok(Some(status)) = host.status(pane).await else {
            continue;
        };
        if status.status.as_deref() != Some("idle") {
            continue;
        }
        let name = session.name.as_str();
        match settle_one(
            host,
            db,
            key,
            state,
            name,
            (pane, status.cwd.as_deref(), status.node.is_some()),
            clock,
        )
        .await
        {
            Ok(Some(step)) => {
                tracing::info!("settle {key}: {step}");
                done.push(step);
            }
            Ok(None) => {}
            Err(e) => tracing::info!("settle {key}: {name}: {}", e.message()),
        }
    }
    Ok(done)
}

/// The expected version of a live ticket's start checkpoint. None of the three identities may be reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Checkpoint {
    incarnation: i64,
    epoch: i64,
    revision: i64,
}

impl Checkpoint {
    /// Set the start brief and take its version on the connection that is inserting the ticket.
    pub(super) fn queue_new(
        conn: &Connection,
        key: &str,
        slug: &str,
        prompt: &str,
    ) -> Result<Self, Error> {
        write_pending(conn, key, slug, prompt)?;
        Self::of(conn, key, slug)?
            .ok_or_else(|| Error::internal(format!("{slug} has no live start checkpoint")))
    }

    pub(super) fn of(conn: &Connection, key: &str, slug: &str) -> Result<Option<Self>, Error> {
        Ok(conn
            .query_row(
                "SELECT a.incarnation, a.epoch, a.start_revision
                 FROM ticket_assignments a JOIN subjects s USING (workspace, slug)
                 WHERE a.workspace=? AND a.slug=? AND s.closed_ts IS NULL",
                [key, slug],
                |r| Self::read(r, 0),
            )
            .optional()?)
    }

    pub(super) fn same_ticket(self, other: Self) -> bool {
        self.incarnation == other.incarnation
    }

    fn read(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            incarnation: row.get(offset)?,
            epoch: row.get(offset + 1)?,
            revision: row.get(offset + 2)?,
        })
    }
}

struct Head {
    slug: String,
    worktree: Option<String>,
    brief: Option<String>,
    checkpoint: Checkpoint,
    other_started: bool,
}

// The minute pass's existing queue rule: the oldest open ticket, unless some other open ticket is already started.
fn read_head(conn: &Connection, key: &str, name: &str) -> Result<Option<Head>, Error> {
    Ok(conn
        .query_row(
            "SELECT s.slug, s.worktree, s.pending_brief, a.incarnation, a.epoch, a.start_revision,
                    EXISTS (SELECT 1 FROM subjects x
                        WHERE x.workspace=s.workspace AND x.session=s.session AND x.closed_ts IS NULL
                          AND x.slug<>s.slug AND x.pending_brief IS NULL)
             FROM subjects s JOIN ticket_assignments a USING (workspace, slug)
             WHERE s.workspace=? AND s.session=? AND s.closed_ts IS NULL
             ORDER BY s.created_ts, s.slug LIMIT 1",
            [key, name],
            |r| {
                Ok(Head {
                    slug: r.get(0)?,
                    worktree: r.get(1)?,
                    brief: r.get(2)?,
                    checkpoint: Checkpoint::read(r, 3)?,
                    other_started: r.get(6)?,
                })
            },
        )
        .optional()?)
}

#[derive(Debug)]
pub(super) struct PendingStart<'a> {
    key: &'a str,
    name: &'a str,
    slug: &'a str,
    text: &'a str,
    checkpoint: Checkpoint,
}

/// The exact consumed revision, and its temporary right to restore the pending brief if definitely unsent.
struct Consumed {
    revision: i64,
    marker: Vec<u8>,
}

/// A claimed start had no blocking peer. Do not introduce one while it can still restore its
/// brief: that restore would add an unchecked hard edge. Only writers introducing a blocking peer
/// can supersede an expired claim; a late response from it then cannot rearm.
pub(crate) fn protect_start_retry(
    conn: &Connection,
    key: &str,
    change: QueueChange<'_>,
    now: f64,
) -> Result<(), Error> {
    macro_rules! blocked_claim {
        ($scope:literal) => {
            concat!(
                "SELECT s.session, s.slug, g.slug, m.slug, m.ts
                 FROM starting_tickets m JOIN subjects s ON s.workspace=m.project AND s.session=m.session
                 JOIN ticket_assignments a ON a.workspace=s.workspace AND a.slug=s.slug AND m.slug=",
                claim_marker_sql!(),
                " JOIN subjects g ON ",
                prevents_start_sql!(),
                " WHERE m.project=? AND ",
                $scope,
                " AND s.closed_ts IS NULL AND s.pending_brief IS NULL
                  ORDER BY g.created_ts, g.slug LIMIT 1"
            )
        };
    }
    let (sql, subject) = match change {
        QueueChange::NewPeer(slug) => (blocked_claim!("g.slug=?"), slug),
        QueueChange::Combined(session) => (blocked_claim!("m.session=?"), session),
    };
    let claim = conn
        .prepare_cached(sql)?
        .query_row([key, subject], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, f64>(4)?,
            ))
        })
        .optional()?;
    if let Some((session, starting, peer, marker, since)) = claim {
        if since > now - STARTING_FOR {
            return Err(Error::refused(format!(
                "{peer} would block {starting}, whose start on {session} is in flight: retry after its start finishes"
            )));
        }
        clear_marker(conn, key, &session, marker)?;
    }
    Ok(())
}

/// Scope a retry guard to a new peer, or to the whole destination of a bulk queue combination.
/// A live exact claim in the destination had no blocking peer before the combination.
#[derive(Clone, Copy)]
pub(crate) enum QueueChange<'a> {
    NewPeer(&'a str),
    Combined(&'a str),
}

impl<'a> PendingStart<'a> {
    pub(super) fn new(
        key: &'a str,
        name: &'a str,
        slug: &'a str,
        text: &'a str,
        checkpoint: Checkpoint,
    ) -> Self {
        Self {
            key,
            name,
            slug,
            text,
            checkpoint,
        }
    }

    /// The dispatch already prepared the session. Contend with the scheduler for the same queued start.
    pub(super) async fn prompt(
        &self,
        host: &dyn SessionHost,
        db: &Mutex<Db>,
        pane: &str,
        now: f64,
    ) -> Result<bool, Error> {
        let Some(consumed) = self.consume(&lock(db), now)? else {
            return Ok(false);
        };
        let outcome = host.prompt(pane, self.text).await;
        self.complete(
            &lock(db),
            consumed,
            outcome.as_ref().is_err_and(undelivered),
        )?;
        if let Err(e) = outcome {
            tracing::info!(
                "dispatch {} {}: {}: start prompt: {}",
                self.key,
                self.slug,
                self.name,
                e.message()
            );
            return Ok(false);
        }
        Ok(true)
    }

    /// Claim before touching the host. A stale selection neither writes history nor consumes a replacement brief.
    fn consume(&self, db: &Db, now: f64) -> Result<Option<Consumed>, Error> {
        db.tx(|conn| {
            let changed = conn.execute(
                concat!(
                    "UPDATE subjects AS s SET pending_brief=NULL, started_ts=:now
                 WHERE s.workspace=:key AND s.slug=:slug AND s.session=:name
                   AND s.closed_ts IS NULL AND s.pending_brief=:text
                   AND EXISTS (SELECT 1 FROM ticket_assignments a
                       WHERE a.workspace=s.workspace AND a.slug=s.slug AND a.incarnation=:incarnation
                         AND a.epoch=:epoch AND a.start_revision=:revision)
                   AND NOT EXISTS (SELECT 1 FROM starting_tickets
                       WHERE project=:key AND session=:name AND ts>:starting_since AND ",
                   move_marker_sql!(),
                   ")
                   AND NOT EXISTS (SELECT 1 FROM subjects g WHERE ",
                   prevents_start_sql!(),
                   ")"
                ),
                named_params! {
                    ":now": now, ":key": self.key, ":slug": self.slug, ":name": self.name, ":text": self.text,
                    ":incarnation": self.checkpoint.incarnation, ":epoch": self.checkpoint.epoch,
                    ":revision": self.checkpoint.revision, ":starting_since": now - STARTING_FOR,
                },
            )?;
            if changed == 0 {
                return Ok(None);
            }
            // Read after the trigger, in this transaction. SQLite's UPDATE RETURNING would see pre-trigger values.
            let consumed = conn.query_row(
                concat!(
                    "SELECT a.start_revision, ",
                    claim_marker_sql!(),
                    " FROM ticket_assignments a WHERE a.incarnation=?"
                ),
                [self.checkpoint.incarnation],
                |r| Ok(Consumed { revision: r.get(0)?, marker: r.get(1)? }),
            )?;
            conn.execute(
                "INSERT INTO starting_tickets (project, session, slug, ts) VALUES (?, ?, ?, ?)",
                rusqlite::params![self.key, self.name, consumed.marker, now],
            )?;
            started_history(
                conn,
                self.key,
                self.slug,
                Some(self.name),
                now,
                format!("started:{}:{}", self.checkpoint.incarnation, consumed.revision),
            )?;
            Ok(Some(consumed))
        })
    }

    /// Restore only the checkpoint this attempt consumed. A later write, even of identical text, supersedes it.
    fn complete(&self, db: &Db, consumed: Consumed, retry: bool) -> Result<(), Error> {
        if !retry {
            return clear_marker(db.conn(), self.key, self.name, consumed.marker);
        }
        db.tx(|conn| {
            conn.execute(
                "UPDATE subjects AS s SET pending_brief=:text
                 WHERE s.workspace=:key AND s.slug=:slug AND s.session=:name
                   AND s.closed_ts IS NULL AND s.pending_brief IS NULL
                   AND EXISTS (SELECT 1 FROM starting_tickets
                       WHERE project=:key AND session=:name AND slug=:marker)
                   AND EXISTS (SELECT 1 FROM ticket_assignments a
                       WHERE a.workspace=s.workspace AND a.slug=s.slug AND a.incarnation=:incarnation
                         AND a.epoch=:epoch AND a.start_revision=:revision)",
                named_params! {
                    ":text": self.text, ":key": self.key, ":slug": self.slug, ":name": self.name,
                    ":incarnation": self.checkpoint.incarnation, ":epoch": self.checkpoint.epoch,
                    ":revision": consumed.revision, ":marker": consumed.marker,
                },
            )?;
            clear_marker(conn, self.key, self.name, consumed.marker)
        })
    }
}

/// Persist the start before calling the actor. A lost answer may mean the ticket is already running.
async fn start_selected(
    host: &dyn SessionHost,
    db: &Mutex<Db>,
    pane: &str,
    dir: Option<&str>,
    pending: &PendingStart<'_>,
    now: f64,
) -> Result<Option<String>, Error> {
    let Some(consumed) = pending.consume(&lock(db), now)? else {
        return Ok(None);
    };
    let outcome = start_ticket(host, pane, dir, pending.text).await;
    finish_start(db, pending, consumed, outcome)
}

fn finish_start(
    db: &Mutex<Db>,
    pending: &PendingStart<'_>,
    consumed: Consumed,
    outcome: Result<(), StartError>,
) -> Result<Option<String>, Error> {
    let retry = match &outcome {
        Ok(()) => false,
        Err(StartError::Unsent(_)) => true,
        Err(StartError::Prompt(e)) => undelivered(e),
    };
    pending.complete(&lock(db), consumed, retry)?;
    match outcome {
        Ok(()) => Ok(Some(did(
            pending.name,
            &format!("started {}", pending.slug),
        ))),
        Err(StartError::Unsent(e) | StartError::Prompt(e)) => Err(e),
    }
}

/// One idle session's step in [`settle_sessions`], if it needs one.
async fn settle_one(
    host: &dyn SessionHost,
    db: &Mutex<Db>,
    key: &str,
    state: &Path,
    name: &str,
    (pane, cwd, on_node): (&str, Option<&str>, bool),
    clock: &dyn Clock,
) -> Result<Option<String>, Error> {
    let running = {
        let db = lock(db);
        if starting(&db, key, name, clock.now())? {
            return Ok(None);
        }
        let head = read_head(db.conn(), key, name)?;
        if head.as_ref().is_some_and(|head| head.other_started) {
            // Not the cwd: a relaunch puts the session back home, at work or not.
            return Ok(None);
        }
        head
    };
    let home = session_dir(name, state)?.to_string_lossy().into_owned();
    let Some(ticket) = running else {
        if on_node || is_at(cwd, &home) {
            return Ok(None);
        }
        host.move_session(pane, &home).await?;
        return Ok(Some(did(name, "moved home")));
    };
    let worktree = ticket.worktree.filter(|w| Path::new(w).is_dir());
    match (ticket.brief, worktree) {
        (Some(text), worktree) => {
            // No worktree on disk: it starts in the session's own directory, never in another ticket's worktree.
            let dir = worktree.unwrap_or_else(|| {
                tracing::info!(
                    "settle {key}: {name}: {} has no worktree on disk; starting it in {home}",
                    ticket.slug
                );
                home.clone()
            });
            let pending = PendingStart::new(key, name, &ticket.slug, &text, ticket.checkpoint);
            start_selected(
                host,
                db,
                pane,
                (!on_node).then_some(dir.as_str()),
                &pending,
                clock.now(),
            )
            .await
        }
        (None, Some(worktree)) if !on_node && !is_at(cwd, &worktree) => {
            host.move_session(pane, &worktree).await?;
            Ok(Some(did(name, &format!("moved back into {}", ticket.slug))))
        }
        (None, _) => Ok(None),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test fails by panicking")]
mod tests {
    use std::sync::{Arc, Barrier};

    use overlord_core::FixedClock;

    use super::*;
    use crate::rpc::fake::FakeHost;
    use crate::session_host::RpcHost;

    const KEY: &str = "/test/start";
    const TEXT: &str = "Start the ticket";
    const NOW: f64 = 10.0;

    fn fixture() -> (Arc<Mutex<Db>>, FakeHost, RpcHost) {
        actor(overlord_db::testdb())
    }

    fn actor(db: Db) -> (Arc<Mutex<Db>>, FakeHost, RpcHost) {
        let db = seeded(db);
        let backend = FakeHost::new();
        backend.rpc().child("Ann");
        let host = RpcHost::new(Arc::new(backend.clone()), Arc::clone(&db));
        (db, backend, host)
    }

    fn seeded(db: Db) -> Arc<Mutex<Db>> {
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/test/start', 0, 0);
                 INSERT INTO sessions (workspace, name, profile, pane, created_ts)
                   VALUES ('/test/start', 'Ann', 'worker', 'Ann', 0), ('/test/start', 'Bob', 'worker', NULL, 0);
                 INSERT INTO subjects (workspace, slug, session, created_ts)
                   VALUES ('/test/start', 'fix', 'Ann', 0);",
            )
            .unwrap();
        set_pending(&db, KEY, "fix", TEXT).unwrap();
        Arc::new(Mutex::new(db))
    }

    fn snapshot(db: &Mutex<Db>) -> Head {
        read_head(lock(db).conn(), KEY, "Ann").unwrap().unwrap()
    }

    fn claim(head: &Head) -> PendingStart<'_> {
        PendingStart {
            key: KEY,
            name: "Ann",
            slug: &head.slug,
            text: head.brief.as_deref().unwrap(),
            checkpoint: head.checkpoint,
        }
    }

    fn started_count(db: &Mutex<Db>) -> i64 {
        lock(db)
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM ticket_history WHERE workspace=? AND slug='fix' AND kind='dispatched'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[tokio::test]
    async fn one_of_two_same_snapshot_attempts_moves_and_prompts_once() {
        let world = overlord_testkit::World::new();
        let path = overlord_db::path_in(&world.state_dir());
        let open = || Db::open(&path, &world.env).unwrap();
        let (db, backend, host) = actor(open());
        let other = Mutex::new(open());
        let worktree = tempfile::tempdir().unwrap();
        let dir = worktree.path().to_str();
        let (first, second) = (snapshot(&db), snapshot(&other));
        let ready = Barrier::new(2);
        let runtime = tokio::runtime::Handle::current();
        let attempt = |db: &Mutex<Db>, selected: &Head| {
            ready.wait();
            runtime.block_on(start_selected(&host, db, "Ann", dir, &claim(selected), NOW))
        };
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| attempt(&db, &first));
            let b = scope.spawn(|| attempt(&other, &second));
            (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
        });
        assert_ne!(a.is_some(), b.is_some());
        assert_eq!(a.or(b).as_deref(), Some("Ann started fix"));
        assert_eq!(
            backend.rpc().calls,
            [
                "freshSession Ann".to_owned(),
                format!("move Ann {}", worktree.path().display()),
                format!("prompt Ann {TEXT}"),
            ]
        );
        assert_eq!(started_count(&db), 1);
        assert!(snapshot(&db).brief.is_none());
    }

    #[tokio::test]
    async fn direct_and_periodic_start_contend_after_the_last_owned_marker_is_cleared() {
        for direct_first in [false, true] {
            let (db, backend, host) = fixture();
            let head = snapshot(&db);
            let pending = claim(&head);
            let (ours, other) = {
                let db = lock(&db);
                let ours = DispatchMarker::insert(&db, KEY, "Ann", NOW).unwrap();
                let other = DispatchMarker::insert(&db, KEY, "Ann", NOW).unwrap();
                mark_starting(&db, KEY, "Ann", "fix", NOW).unwrap();
                ours.clear(db.conn()).unwrap();
                clear_starting(&db, KEY, "Ann", "fix").unwrap();
                (ours, other)
            };
            assert!(!pending.prompt(&host, &db, "Ann", NOW).await.unwrap());
            assert!(
                start_selected(&host, &db, "Ann", None, &pending, NOW)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert_eq!(snapshot(&db).brief.as_deref(), Some(TEXT));
            assert_eq!(backend.rpc().calls, Vec::<String>::new());

            {
                let db = lock(&db);
                other.clear(db.conn()).unwrap();
                // A late cleanup does not create a marker or change the next admission.
                ours.clear(db.conn()).unwrap();
            }
            if direct_first {
                assert!(pending.prompt(&host, &db, "Ann", NOW).await.unwrap());
                assert!(
                    start_selected(&host, &db, "Ann", None, &pending, NOW)
                        .await
                        .unwrap()
                        .is_none()
                );
            } else {
                assert_eq!(
                    start_selected(&host, &db, "Ann", None, &pending, NOW)
                        .await
                        .unwrap()
                        .as_deref(),
                    Some("Ann started fix")
                );
                assert!(!pending.prompt(&host, &db, "Ann", NOW).await.unwrap());
            }
            assert_eq!(
                backend
                    .rpc()
                    .calls
                    .iter()
                    .filter(|call| call.starts_with("prompt "))
                    .count(),
                1
            );
            assert_eq!(started_count(&db), 1);
            assert!(snapshot(&db).brief.is_none());
        }
    }

    #[tokio::test]
    async fn stale_selection_with_same_brief_never_touches_the_actor() {
        for write in [
            // Same assignment, same text and timestamp, but a different pending write.
            "UPDATE subjects SET pending_brief=pending_brief WHERE slug='fix'",
            // Assignment returns to the same holder without touching the brief or its revision.
            "UPDATE subjects SET session='Bob' WHERE slug='fix';
             UPDATE subjects SET session='Ann' WHERE slug='fix'",
            // Closing the ticket does not need to touch any start checkpoint fields.
            "UPDATE subjects SET closed_ts=7 WHERE slug='fix'",
            // A replacement for the closed ticket gets the same slug, holder, brief and checkpoint revision.
            "UPDATE subjects SET closed_ts=7 WHERE slug='fix';
             INSERT OR REPLACE INTO subjects (workspace, slug, session, created_ts)
                 VALUES ('/test/start', 'fix', 'Ann', 0);
             UPDATE subjects SET pending_brief='Start the ticket' WHERE slug='fix'",
        ] {
            let (db, backend, host) = fixture();
            let old = snapshot(&db);
            lock(&db).conn().execute_batch(write).unwrap();
            assert!(!claim(&old).prompt(&host, &db, "Ann", NOW).await.unwrap());
            assert!(
                start_selected(&host, &db, "Ann", Some("/unused"), &claim(&old), NOW)
                    .await
                    .unwrap()
                    .is_none()
            );
            let brief = lock(&db)
                .conn()
                .query_row::<String, _, _>(
                    "SELECT pending_brief FROM subjects WHERE workspace=? AND slug='fix'",
                    [KEY],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(brief, TEXT, "{write}");
            assert_eq!(backend.rpc().calls, Vec::<String>::new(), "{write}");
            assert_eq!(started_count(&db), 0);
        }
    }

    #[tokio::test]
    async fn a_fast_start_or_a_newly_started_sibling_blocks_stale_periodic_admission() {
        for write in [
            "INSERT INTO starting_tickets (project, session, slug, ts) VALUES ('/test/start', 'Ann', 'fix', 9)",
            "INSERT INTO subjects (workspace, slug, session, created_ts, started_ts)
                VALUES ('/test/start', 'other', 'Ann', 8, 9)",
        ] {
            let (db, backend, host) = fixture();
            let selected = snapshot(&db);
            lock(&db).conn().execute_batch(write).unwrap();
            assert!(
                start_selected(&host, &db, "Ann", Some("/unused"), &claim(&selected), NOW)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert_eq!(snapshot(&db).brief.as_deref(), Some(TEXT), "{write}");
            assert_eq!(backend.rpc().calls, Vec::<String>::new(), "{write}");
            assert_eq!(started_count(&db), 0);
        }
    }

    #[test]
    fn a_claimed_start_can_rearm_without_a_new_peer_creating_a_cycle() {
        use crate::store::{task_deps, tickets};

        let (db, _, _) = fixture();
        let head = snapshot(&db);
        let start = claim(&head);
        let db = lock(&db);
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, 'peer', 'Bob', 1)",
                [KEY],
            )
            .unwrap();
        let consumed = start.consume(&db, NOW).unwrap().unwrap();
        task_deps::declare(&db, KEY, "peer", "fix", "needs it", "Bob", NOW).unwrap();

        // The later peer already runs. Moving it here would prevent a definite refusal
        // from restoring fix's brief without creating a cycle.
        let error = tickets::assign(&db, KEY, "peer", "Ann", NOW + 1.0).unwrap_err();
        assert!(
            error
                .message()
                .contains("fix, whose start on Ann is in flight")
        );
        assert_eq!(
            ticket_session_of(&db, KEY, "peer").unwrap().as_deref(),
            Some("Bob")
        );

        start.complete(&db, consumed, true).unwrap();
        assert_eq!(pending(&db, KEY, "fix").unwrap().as_deref(), Some(TEXT));
        let error = tickets::assign(&db, KEY, "peer", "Ann", NOW + 2.0).unwrap_err();
        assert!(error.message().contains("peer → fix → peer"));

        task_deps::resolve(&db, KEY, "peer", "fix", "user", NOW + 3.0).unwrap();
        tickets::assign(&db, KEY, "peer", "Ann", NOW + 4.0).unwrap();
        let error =
            task_deps::declare(&db, KEY, "peer", "fix", "needs it", "Ann", NOW + 5.0).unwrap_err();
        assert!(error.message().contains("fix → peer → fix"));
    }

    #[test]
    fn a_main_rename_cannot_preempt_the_destination_sessions_start_retry() {
        use crate::store::{sessions, task_deps};

        let (db, _, _) = fixture();
        let head = snapshot(&db);
        let start = claim(&head);
        let db = lock(&db);
        db.conn()
            .execute_batch(
                "INSERT INTO sessions (workspace, name, profile, main, created_ts)
                   VALUES ('/test/start', 'Lead', 'lead', 1, 0);
                 INSERT INTO subjects (workspace, slug, session, created_ts)
                   VALUES ('/test/start', 'peer', 'Lead', 1);",
            )
            .unwrap();
        let consumed = start.consume(&db, NOW).unwrap().unwrap();
        task_deps::declare(&db, KEY, "peer", "fix", "needs it", "Lead", NOW).unwrap();

        let error = db
            .tx(|_| sessions::write_main(&db, KEY, "Ann", None, None, NOW + 1.0))
            .unwrap_err();
        assert!(
            error
                .message()
                .contains("fix, whose start on Ann is in flight")
        );
        assert_eq!(
            sessions::recorded_main_name(&db, KEY).unwrap().as_deref(),
            Some("Lead")
        );
        assert_eq!(
            ticket_session_of(&db, KEY, "peer").unwrap().as_deref(),
            Some("Lead")
        );
        start.complete(&db, consumed, true).unwrap();
        assert_eq!(pending(&db, KEY, "fix").unwrap().as_deref(), Some(TEXT));
    }

    #[test]
    fn a_late_start_refusal_cannot_rearm_after_a_blocking_peer_supersedes_its_claim() {
        use crate::store::{task_deps, tickets};

        let (db, _, _) = fixture();
        let head = snapshot(&db);
        let start = claim(&head);
        let db = lock(&db);
        let consumed = start.consume(&db, NOW).unwrap().unwrap();
        let later = NOW + STARTING_FOR;
        tickets::add(
            &db,
            KEY,
            &tickets::NewTicket {
                slug: "peer",
                session: Some("Ann"),
                ..tickets::NewTicket::default()
            },
            later,
        )
        .unwrap();
        task_deps::declare(&db, KEY, "peer", "fix", "needs it", "Ann", later).unwrap();
        start.complete(&db, consumed, true).unwrap();
        assert_eq!(pending(&db, KEY, "fix").unwrap(), None);
    }

    #[test]
    fn stale_failure_cannot_restore_an_identical_later_consumption() {
        let (db, _, _) = fixture();
        let first = snapshot(&db);
        let first = claim(&first);
        let consumed = first.consume(&lock(&db), NOW).unwrap().unwrap();
        set_pending(&lock(&db), KEY, "fix", TEXT).unwrap();
        let second = snapshot(&db);
        claim(&second).consume(&lock(&db), NOW).unwrap().unwrap();
        let error = finish_start(
            &db,
            &first,
            consumed,
            Err(StartError::Prompt(Error::refused("not delivered"))),
        )
        .unwrap_err();
        assert_eq!(error.message(), "not delivered");
        assert!(
            snapshot(&db).brief.is_none(),
            "a stale failure must not undo the later consumption at the same timestamp"
        );
        assert_eq!(started_count(&db), 2);
    }

    #[test]
    fn stale_failure_leaves_new_pending_closed_and_replaced_tickets_alone() {
        for (write, expected) in [
            (
                "UPDATE subjects SET pending_brief='New' WHERE slug='fix'",
                Some("New"),
            ),
            (
                "UPDATE subjects SET session='Bob' WHERE slug='fix';
                 UPDATE subjects SET session='Ann' WHERE slug='fix'",
                None,
            ),
            ("UPDATE subjects SET closed_ts=11 WHERE slug='fix'", None),
            (
                "INSERT OR REPLACE INTO subjects (workspace, slug, session, created_ts, started_ts)
                     VALUES ('/test/start', 'fix', 'Ann', 0, 10);
                 UPDATE subjects SET pending_brief='Start the ticket' WHERE slug='fix';
                 UPDATE subjects SET pending_brief=NULL, started_ts=10 WHERE slug='fix'",
                None,
            ),
        ] {
            let (db, _, _) = fixture();
            let head = snapshot(&db);
            let old = claim(&head);
            let consumed = old.consume(&lock(&db), NOW).unwrap().unwrap();
            lock(&db).conn().execute_batch(write).unwrap();
            let error = finish_start(
                &db,
                &old,
                consumed,
                Err(StartError::Unsent(Error::refused("no move"))),
            )
            .unwrap_err();
            assert_eq!(error.message(), "no move");
            assert_eq!(
                pending(&lock(&db), KEY, "fix").unwrap().as_deref(),
                expected,
                "{write}"
            );
        }
    }

    #[tokio::test]
    async fn refused_prompt_rearms_but_an_unanswered_prompt_leaves_the_checkpoint_consumed() {
        for lost in [false, true] {
            let (db, backend, host) = fixture();
            let state = tempfile::tempdir().unwrap();
            {
                let mut rpc = backend.rpc();
                rpc.lose_prompt_answer = lost;
                rpc.prompt_error = (!lost).then(|| "never sent".to_owned());
            }
            let done = settle_sessions(&host, &db, KEY, state.path(), &FixedClock::new(NOW))
                .await
                .unwrap();
            assert_eq!(done, Vec::<String>::new());
            assert_eq!(snapshot(&db).brief.as_deref(), (!lost).then_some(TEXT));
            assert_eq!(started_count(&db), 1);

            {
                let mut rpc = backend.rpc();
                rpc.lose_prompt_answer = false;
                rpc.prompt_error = None;
            }
            let done = settle_sessions(&host, &db, KEY, state.path(), &FixedClock::new(NOW))
                .await
                .unwrap();
            if lost {
                assert_eq!(done, Vec::<String>::new());
                assert_eq!(started_count(&db), 1);
            } else {
                assert_eq!(done, ["Ann started fix"]);
                assert_eq!(started_count(&db), 2);
            }
            let calls = &backend.rpc().calls;
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| *call == "freshSession Ann")
                    .count(),
                if lost { 1 } else { 2 }
            );
            assert_eq!(
                calls
                    .iter()
                    .filter(|call| call.starts_with("prompt "))
                    .collect::<Vec<_>>(),
                [&format!("prompt Ann {TEXT}")]
            );
            assert!(snapshot(&db).brief.is_none());
        }
    }

    #[tokio::test]
    async fn periodic_start_does_not_resend_after_a_live_child_reads_the_brief_without_acking() {
        use std::time::Duration;

        use overlord_core::FakeClock;

        use crate::rpc::on_runtime::OnRuntime;
        use crate::rpc::supervisor::BRIEF_PROMPT_TIMEOUT;
        use crate::tests::rpc_support::{Fake, recorded, spec, supervisor, until_logged};

        let db = seeded(overlord_db::testdb());
        let fake = Fake::new().with("FAKE_AGENT_WITHHOLD_PROMPT", TEXT);
        let clock = FakeClock::new(NOW);
        let guard = Duration::from_secs(5);
        let (supervisor, _, _) = supervisor(&fake, &clock, |_| {});
        let mut launch = spec(&fake);
        launch.session = "Ann".to_owned();
        supervisor.start(&launch).await.unwrap();
        let pid = supervisor.foreground("Ann").await.unwrap().unwrap().pid;
        let backend = OnRuntime::new(
            Arc::new(supervisor.clone()),
            tokio::runtime::Handle::current(),
        );
        let host = RpcHost::new(Arc::new(backend), Arc::clone(&db));
        let state = fake.root().join("state");
        let mut first = Box::pin(settle_sessions(&host, &db, KEY, &state, &clock));
        let receipt = until_logged(&supervisor, "Ann", &fake, |line| {
            line["type"] == "prompt" && line["message"] == TEXT
        });
        tokio::select! {
            biased;
            result = &mut first => panic!("settled before the child read the brief: {result:?}"),
            read = tokio::time::timeout(guard, receipt) => {
                assert!(read.is_ok(), "the live child never read the ticket brief");
            }
        }
        assert!(clock.deadlines().contains(&BRIEF_PROMPT_TIMEOUT));
        clock.advance(BRIEF_PROMPT_TIMEOUT);
        let done = tokio::time::timeout(guard, first).await.unwrap().unwrap();
        assert_eq!(done, Vec::<String>::new());
        assert!(snapshot(&db).brief.is_none());
        assert_eq!(started_count(&db), 1);

        let done =
            tokio::time::timeout(guard, settle_sessions(&host, &db, KEY, &state, &clock)).await;
        assert!(
            done.is_ok(),
            "the next settle must not await another prompt acknowledgment"
        );
        assert_eq!(done.unwrap().unwrap(), Vec::<String>::new());
        // A state round trip fences all earlier reads on the still-live child's stdin.
        let pane = host.status("Ann").await.unwrap().unwrap();
        assert_eq!(pane.status.as_deref(), Some("idle"));
        assert!(fake.processes.alive(pid));
        assert_eq!(
            recorded(&fake)
                .iter()
                .filter(|line| line["type"] == "prompt" && line["message"] == TEXT)
                .count(),
            1
        );
        assert_eq!(
            ticket_session_of(&lock(&db), KEY, "fix")
                .unwrap()
                .as_deref(),
            Some("Ann")
        );
        assert!(snapshot(&db).brief.is_none());
        assert_eq!(started_count(&db), 1);
        supervisor.stop("Ann").await.unwrap();
    }

    #[tokio::test]
    async fn missing_worktree_uses_home_and_a_refused_move_rearms_before_prompting() {
        let (db, backend, host) = fixture();
        let state = tempfile::tempdir().unwrap();
        let missing = state.path().join("not-on-disk");
        lock(&db)
            .conn()
            .execute(
                "UPDATE subjects SET worktree=? WHERE slug='fix'",
                [missing.to_str()],
            )
            .unwrap();
        backend.rpc().refuse_move = true;
        let done = settle_sessions(&host, &db, KEY, state.path(), &FixedClock::new(NOW))
            .await
            .unwrap();
        assert_eq!(done, Vec::<String>::new());
        assert_eq!(snapshot(&db).brief.as_deref(), Some(TEXT));
        assert_eq!(started_count(&db), 1);
        assert!(!backend.rpc().calls.iter().any(|c| c.starts_with("prompt ")));

        backend.rpc().refuse_move = false;
        let done = settle_sessions(&host, &db, KEY, state.path(), &FixedClock::new(NOW))
            .await
            .unwrap();
        assert_eq!(done, ["Ann started fix"]);
        let home = session_dir("Ann", state.path()).unwrap();
        let backend = backend.rpc();
        assert!(
            backend
                .calls
                .contains(&format!("move Ann {}", home.display()))
        );
        assert!(backend.calls.contains(&format!("prompt Ann {TEXT}")));
        assert!(snapshot(&db).brief.is_none());
        assert_eq!(started_count(&db), 2);
    }
}
