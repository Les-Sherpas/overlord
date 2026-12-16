//! `ecluse.db`, one SQLite file in the state dir: the entries, each queue's run-time state, the event log the metrics
//! read, and the API's tokens (hashed). The daemon and the CLI open the same file (WAL), so `ecluse pause` acts on the
//! next pass without the API.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use overlord_core::Error;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use sha2::{Digest as _, Sha256};

use crate::model::{EjectReason, Entry, EntryId, EntryState, QueueKey, RepoName};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  repo TEXT NOT NULL,
  base TEXT NOT NULL,
  pr INTEGER NOT NULL,
  head_sha TEXT NOT NULL,
  title TEXT NOT NULL,
  message TEXT NOT NULL,
  requested_by TEXT NOT NULL,
  via_label INTEGER NOT NULL,
  state TEXT NOT NULL,
  built_on TEXT,
  candidate TEXT,
  candidate_tree TEXT,
  build_started INTEGER,
  landed_sha TEXT,
  eject_reason TEXT,
  detail TEXT,
  check_run_id INTEGER,
  reported TEXT,
  label_cleared INTEGER NOT NULL,
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS entries_one_active
  ON entries(repo, base, pr) WHERE state IN ('queued', 'building', 'passed');
CREATE TABLE IF NOT EXISTS queues (
  repo TEXT NOT NULL,
  base TEXT NOT NULL,
  paused INTEGER NOT NULL DEFAULT 0,
  halted TEXT,
  depth INTEGER,
  reds INTEGER NOT NULL DEFAULT 0,
  last_landed_sha TEXT,
  last_landed_candidate TEXT,
  seen_tip TEXT,
  PRIMARY KEY (repo, base)
);
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  repo TEXT NOT NULL,
  base TEXT NOT NULL,
  entry INTEGER,
  kind TEXT NOT NULL,
  detail TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_by_entry ON events(entry);
CREATE TABLE IF NOT EXISTS tokens (
  name TEXT PRIMARY KEY,
  sha256 TEXT NOT NULL,
  created INTEGER NOT NULL
);
";

/// A queue's run-time state: what `ecluse.toml` does not hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueState {
    pub paused: bool,
    /// Why the queue stopped by itself (a tree mismatch); `ecluse resume` clears it.
    pub halted: Option<String>,
    /// A depth set at run time (lowered after red builds, or by `ecluse depth`); `None`: the file's.
    pub depth: Option<u32>,
    /// Consecutive red builds.
    pub reds: u32,
    /// The commit écluse's last landing made, and the candidate that tested its tree: the next entry builds on that
    /// candidate while the base still is that commit.
    pub last_landed_sha: Option<String>,
    pub last_landed_candidate: Option<String>,
    /// The base tip the last pass read: any other tip that écluse did not land is someone else's push.
    pub seen_tip: Option<String>,
}

/// One row of `events`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Event {
    pub ts: i64,
    pub repo: String,
    pub base: String,
    pub entry: Option<EntryId>,
    pub kind: String,
    pub detail: String,
}

/// The kinds of `events` rows the metrics read.
pub mod kind {
    pub const QUEUED: &str = "entry.queued";
    pub const BUILDING: &str = "entry.building";
    pub const PASSED: &str = "entry.passed";
    pub const LANDED: &str = "entry.landed";
    pub const EJECTED: &str = "entry.ejected";
    /// A build thrown away because an entry ahead of it left, or the base moved.
    pub const REBUILD: &str = "entry.rebuild";
    pub const HALTED: &str = "queue.halted";
    pub const RESUMED: &str = "queue.resumed";
    pub const PAUSED: &str = "queue.paused";
    pub const DEPTH: &str = "queue.depth";
    pub const BASE_MOVED: &str = "queue.base_moved";
}

/// What may change on an entry, one write each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryChange<'a> {
    Building {
        built_on: &'a str,
        candidate: &'a str,
        candidate_tree: &'a str,
        started: i64,
    },
    Passed,
    /// Back to `queued`, its candidate thrown away.
    Requeued,
    Landed {
        sha: &'a str,
    },
    Ejected {
        reason: EjectReason,
        detail: &'a str,
    },
    Reported {
        check_run_id: u64,
        reported: &'a str,
    },
    LabelCleared,
}

/// A new entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry<'a> {
    pub queue: &'a QueueKey,
    pub pr: u64,
    pub head_sha: &'a str,
    pub title: &'a str,
    pub message: &'a str,
    pub requested_by: &'a str,
    pub via_label: bool,
}

#[derive(Debug, Clone)]
pub struct Store(Arc<Mutex<Connection>>);

impl Store {
    pub const FILE: &'static str = "ecluse.db";

    pub fn open(state_dir: &Path) -> Result<Store, Error> {
        let path = state_dir.join(Self::FILE);
        let conn = Connection::open(&path)?;
        Self::init(conn)
    }

    pub fn in_memory() -> Result<Store, Error> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store, Error> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Store(Arc::new(Mutex::new(conn))))
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves the connection usable: SQLite rolls back an open statement itself.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn insert_entry(&self, e: &NewEntry<'_>, now: i64) -> Result<Entry, Error> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO entries (repo, base, pr, head_sha, title, message, requested_by, via_label, state,
               label_cleared, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'queued', ?9, ?10, ?10)",
            params![
                e.queue.repo.to_string(),
                e.queue.base,
                to_sql(e.pr)?,
                e.head_sha,
                e.title,
                e.message,
                e.requested_by,
                e.via_label,
                !e.via_label,
                now
            ],
        )?;
        let id = conn.last_insert_rowid();
        insert_event(
            &conn,
            now,
            e.queue,
            Some(id),
            kind::QUEUED,
            &format!("#{} {}", e.pr, e.head_sha),
        )?;
        drop(conn);
        self.entry(id)?
            .ok_or_else(|| Error::internal(format!("entry {id} vanished after its insert")))
    }

    pub fn entry(&self, id: EntryId) -> Result<Option<Entry>, Error> {
        self.conn()
            .query_row(&format!("{SELECT_ENTRY} WHERE id = ?1"), [id], entry_of)
            .optional()?
            .transpose()
    }

    /// The queue's queued, building and passed entries, in queue order.
    pub fn active(&self, q: &QueueKey) -> Result<Vec<Entry>, Error> {
        self.entries_where(
            "WHERE repo = ?1 AND base = ?2 AND state IN ('queued', 'building', 'passed') ORDER BY id",
            q,
        )
    }

    /// The queue's entries that left it with their label still to take off.
    pub fn labels_to_clear(&self, q: &QueueKey) -> Result<Vec<Entry>, Error> {
        self.entries_where(
            "WHERE repo = ?1 AND base = ?2 AND state IN ('landed', 'ejected') AND label_cleared = 0 ORDER BY id",
            q,
        )
    }

    /// The queue's last `limit` entries that landed or left.
    pub fn recent(&self, q: &QueueKey, limit: u32) -> Result<Vec<Entry>, Error> {
        let mut rows = self.entries_where(
            &format!(
                "WHERE repo = ?1 AND base = ?2 AND state IN ('landed', 'ejected') ORDER BY id DESC LIMIT {limit}"
            ),
            q,
        )?;
        rows.reverse();
        Ok(rows)
    }

    fn entries_where(&self, filter: &str, q: &QueueKey) -> Result<Vec<Entry>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("{SELECT_ENTRY} {filter}"))?;
        let rows = stmt.query_map(params![q.repo.to_string(), q.base], entry_of)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    /// How many entries are building across every queue: the fleet budget's count.
    pub fn building_count(&self) -> Result<u32, Error> {
        let n: i64 = self.conn().query_row(
            "SELECT count(*) FROM entries WHERE state = 'building'",
            [],
            |r| r.get(0),
        )?;
        u32::try_from(n).map_err(Error::internal)
    }

    /// Apply `change` to entry `e`, with its event.
    pub fn change(&self, e: &Entry, change: &EntryChange<'_>, now: i64) -> Result<(), Error> {
        let conn = self.conn();
        let id = e.id;
        let event: Option<(&str, String)> = match change {
            EntryChange::Building {
                built_on,
                candidate,
                candidate_tree,
                started,
            } => {
                conn.execute(
                    "UPDATE entries SET state = 'building', built_on = ?2, candidate = ?3, candidate_tree = ?4,
                       build_started = ?5, updated = ?6 WHERE id = ?1",
                    params![id, built_on, candidate, candidate_tree, started, now],
                )?;
                Some((kind::BUILDING, format!("{candidate} on {built_on}")))
            }
            EntryChange::Passed => {
                conn.execute(
                    "UPDATE entries SET state = 'passed', updated = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
                Some((kind::PASSED, e.candidate.clone().unwrap_or_default()))
            }
            EntryChange::Requeued => {
                conn.execute(
                    "UPDATE entries SET state = 'queued', built_on = NULL, candidate = NULL, candidate_tree = NULL,
                       build_started = NULL, updated = ?2 WHERE id = ?1",
                    params![id, now],
                )?;
                Some((kind::REBUILD, e.candidate.clone().unwrap_or_default()))
            }
            EntryChange::Landed { sha } => {
                conn.execute(
                    "UPDATE entries SET state = 'landed', landed_sha = ?2, updated = ?3 WHERE id = ?1",
                    params![id, sha, now],
                )?;
                Some((kind::LANDED, (*sha).to_owned()))
            }
            EntryChange::Ejected { reason, detail } => {
                conn.execute(
                    "UPDATE entries SET state = 'ejected', eject_reason = ?2, detail = ?3, updated = ?4 WHERE id = ?1",
                    params![id, reason.as_str(), detail, now],
                )?;
                Some((kind::EJECTED, format!("{} {detail}", reason.as_str())))
            }
            EntryChange::Reported {
                check_run_id,
                reported,
            } => {
                conn.execute(
                    "UPDATE entries SET check_run_id = ?2, reported = ?3 WHERE id = ?1",
                    params![id, to_sql(*check_run_id)?, reported],
                )?;
                None
            }
            EntryChange::LabelCleared => {
                conn.execute("UPDATE entries SET label_cleared = 1 WHERE id = ?1", [id])?;
                None
            }
        };
        if let Some((kind, detail)) = event {
            insert_event(&conn, now, &e.queue, Some(id), kind, &detail)?;
        }
        Ok(())
    }

    pub fn queue_state(&self, q: &QueueKey) -> Result<QueueState, Error> {
        Ok(self
            .conn()
            .query_row(
                "SELECT paused, halted, depth, reds, last_landed_sha, last_landed_candidate, seen_tip
                 FROM queues WHERE repo = ?1 AND base = ?2",
                params![q.repo.to_string(), q.base],
                |r| {
                    Ok(QueueState {
                        paused: r.get(0)?,
                        halted: r.get(1)?,
                        depth: r.get(2)?,
                        reds: r.get(3)?,
                        last_landed_sha: r.get(4)?,
                        last_landed_candidate: r.get(5)?,
                        seen_tip: r.get(6)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_queue_state(&self, q: &QueueKey, s: &QueueState) -> Result<(), Error> {
        self.conn().execute(
            "INSERT INTO queues (repo, base, paused, halted, depth, reds, last_landed_sha, last_landed_candidate, seen_tip)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (repo, base) DO UPDATE SET paused = ?3, halted = ?4, depth = ?5, reds = ?6,
               last_landed_sha = ?7, last_landed_candidate = ?8, seen_tip = ?9",
            params![
                q.repo.to_string(),
                q.base,
                s.paused,
                s.halted,
                s.depth,
                s.reds,
                s.last_landed_sha,
                s.last_landed_candidate,
                s.seen_tip
            ],
        )?;
        Ok(())
    }

    /// Change the queue's state with `f`, logging `kind` with `detail`.
    pub fn update_queue(
        &self,
        q: &QueueKey,
        kind: &str,
        detail: &str,
        now: i64,
        f: impl FnOnce(&mut QueueState),
    ) -> Result<QueueState, Error> {
        let mut s = self.queue_state(q)?;
        f(&mut s);
        self.set_queue_state(q, &s)?;
        self.event(q, None, kind, detail, now)?;
        Ok(s)
    }

    pub fn event(
        &self,
        q: &QueueKey,
        entry: Option<EntryId>,
        kind: &str,
        detail: &str,
        now: i64,
    ) -> Result<(), Error> {
        insert_event(&self.conn(), now, q, entry, kind, detail)
    }

    /// Every event of the queue (`None`: of every queue) since `since`, oldest first.
    pub fn events(&self, q: Option<&QueueKey>, since: i64) -> Result<Vec<Event>, Error> {
        let conn = self.conn();
        let (repo, base) = q.map_or((String::new(), String::new()), |q| {
            (q.repo.to_string(), q.base.clone())
        });
        let mut stmt = conn.prepare(
            "SELECT ts, repo, base, entry, kind, detail FROM events
             WHERE ts >= ?1 AND (?2 = '' OR (repo = ?2 AND base = ?3)) ORDER BY id",
        )?;
        let rows = stmt.query_map(params![since, repo, base], |r| {
            Ok(Event {
                ts: r.get(0)?,
                repo: r.get(1)?,
                base: r.get(2)?,
                entry: r.get(3)?,
                kind: r.get(4)?,
                detail: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Store `token`'s hash under `name`, replacing an older one.
    pub fn add_token(&self, name: &str, token: &str, now: i64) -> Result<(), Error> {
        self.conn().execute(
            "INSERT INTO tokens (name, sha256, created) VALUES (?1, ?2, ?3)
             ON CONFLICT (name) DO UPDATE SET sha256 = ?2, created = ?3",
            params![name, token_hash(token), now],
        )?;
        Ok(())
    }

    pub fn revoke_token(&self, name: &str) -> Result<bool, Error> {
        Ok(self
            .conn()
            .execute("DELETE FROM tokens WHERE name = ?1", [name])?
            > 0)
    }

    /// The name of the token `token` is, if any.
    pub fn token_name(&self, token: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn()
            .query_row(
                "SELECT name FROM tokens WHERE sha256 = ?1",
                [token_hash(token)],
                |r| r.get(0),
            )
            .optional()?)
    }
}

/// A pull request number or check run id as SQLite's INTEGER (i64).
fn to_sql(v: u64) -> Result<i64, Error> {
    i64::try_from(v).map_err(|_| Error::refused(format!("{v} does not fit an SQLite integer")))
}

fn from_sql(v: i64) -> Result<u64, Error> {
    u64::try_from(v).map_err(|_| Error::internal(format!("a negative number ({v}) in the store")))
}

fn token_hash(token: &str) -> String {
    crate::model::hex(&Sha256::digest(token.as_bytes()))
}

fn insert_event(
    conn: &Connection,
    now: i64,
    q: &QueueKey,
    entry: Option<EntryId>,
    kind: &str,
    detail: &str,
) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO events (ts, repo, base, entry, kind, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![now, q.repo.to_string(), q.base, entry, kind, detail],
    )?;
    Ok(())
}

const SELECT_ENTRY: &str = "SELECT id, repo, base, pr, head_sha, title, message, requested_by, via_label, state, built_on,
  candidate, candidate_tree, build_started, landed_sha, eject_reason, detail, check_run_id, reported, label_cleared,
  created, updated FROM entries";

/// A row of [`SELECT_ENTRY`]; the inner error is a value the table should never hold.
fn entry_of(r: &Row<'_>) -> rusqlite::Result<Result<Entry, Error>> {
    let repo: String = r.get(1)?;
    let state: String = r.get(9)?;
    let reason: Option<String> = r.get(15)?;
    let build = || -> Result<Entry, Error> {
        Ok(Entry {
            id: r.get(0)?,
            queue: QueueKey {
                repo: RepoName::parse(&repo)?,
                base: r.get(2)?,
            },
            pr: from_sql(r.get(3)?)?,
            head_sha: r.get(4)?,
            title: r.get(5)?,
            message: r.get(6)?,
            requested_by: r.get(7)?,
            via_label: r.get(8)?,
            state: EntryState::parse(&state)?,
            built_on: r.get(10)?,
            candidate: r.get(11)?,
            candidate_tree: r.get(12)?,
            build_started: r.get(13)?,
            landed_sha: r.get(14)?,
            eject_reason: reason.as_deref().map(EjectReason::parse).transpose()?,
            detail: r.get(16)?,
            check_run_id: r.get::<_, Option<i64>>(17)?.map(from_sql).transpose()?,
            reported: r.get(18)?,
            label_cleared: r.get(19)?,
            created: r.get(20)?,
            updated: r.get(21)?,
        })
    };
    Ok(build())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn key() -> QueueKey {
        QueueKey {
            repo: RepoName::parse("o/r").unwrap(),
            base: "main".to_owned(),
        }
    }

    fn new<'a>(q: &'a QueueKey, pr: u64, head: &'a str) -> NewEntry<'a> {
        NewEntry {
            queue: q,
            pr,
            head_sha: head,
            title: "t",
            message: "",
            requested_by: "label",
            via_label: true,
        }
    }

    #[test]
    fn a_pull_request_is_active_once_per_queue() {
        let s = Store::in_memory().unwrap();
        let q = key();
        let e = s.insert_entry(&new(&q, 7, "aaa"), 1).unwrap();
        assert_eq!(
            (e.state, e.via_label, e.label_cleared),
            (EntryState::Queued, true, false)
        );
        assert!(
            s.insert_entry(&new(&q, 7, "bbb"), 2).is_err(),
            "one active entry per pull request"
        );
        s.change(
            &e,
            &EntryChange::Ejected {
                reason: EjectReason::HeadMoved,
                detail: "x",
            },
            3,
        )
        .unwrap();
        let again = s.insert_entry(&new(&q, 7, "bbb"), 4).unwrap();
        assert_eq!(s.active(&q).unwrap(), vec![again]);
        assert_eq!(
            s.labels_to_clear(&q).unwrap()[0].eject_reason,
            Some(EjectReason::HeadMoved)
        );
    }

    #[test]
    fn a_requeued_entry_loses_its_candidate_and_logs_the_rebuild() {
        let s = Store::in_memory().unwrap();
        let q = key();
        let e = s.insert_entry(&new(&q, 1, "h"), 1).unwrap();
        let change = EntryChange::Building {
            built_on: "b",
            candidate: "c",
            candidate_tree: "t",
            started: 2,
        };
        s.change(&e, &change, 2).unwrap();
        assert_eq!(s.building_count().unwrap(), 1);
        let built = s.entry(e.id).unwrap().unwrap();
        assert_eq!(
            (built.candidate.as_deref(), built.build_started),
            (Some("c"), Some(2))
        );
        s.change(&built, &EntryChange::Requeued, 3).unwrap();
        let back = s.entry(e.id).unwrap().unwrap();
        assert_eq!((back.state, back.candidate), (EntryState::Queued, None));
        let kinds: Vec<String> = s
            .events(Some(&q), 0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(kinds, [kind::QUEUED, kind::BUILDING, kind::REBUILD]);
    }

    #[test]
    fn a_token_is_found_by_its_value_and_stored_only_as_a_hash() {
        let s = Store::in_memory().unwrap();
        s.add_token("overlord", "secret-value", 1).unwrap();
        assert_eq!(
            s.token_name("secret-value").unwrap().as_deref(),
            Some("overlord")
        );
        assert_eq!(s.token_name("other").unwrap(), None);
        let stored: String = s
            .conn()
            .query_row("SELECT sha256 FROM tokens", [], |r| r.get(0))
            .unwrap();
        assert!(!stored.contains("secret"));
        assert!(s.revoke_token("overlord").unwrap());
        assert_eq!(s.token_name("secret-value").unwrap(), None);
    }

    #[test]
    fn queue_state_defaults_until_written() {
        let s = Store::in_memory().unwrap();
        let q = key();
        assert_eq!(s.queue_state(&q).unwrap(), QueueState::default());
        let st = s
            .update_queue(&q, kind::PAUSED, "by cli", 5, |st| st.paused = true)
            .unwrap();
        assert!(st.paused);
        assert!(s.queue_state(&q).unwrap().paused);
    }
}
