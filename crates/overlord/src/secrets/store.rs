//! The host's secrets, each sealed with age to the host's recipient in `state.db`
//! (`secrets`), and their journal (`secret_events`). Sealing needs only the public recipient; opening needs the
//! identity, which lives in another file than the db. Nothing here writes a value anywhere but into an age file, and
//! no refusal names one.
//!
//! A sealed value is one binary (unarmored) age file whose plaintext is `overlord-secret/1\n<scope>\n<name>\n<value>`:
//! opening checks that header, so a blob copied onto another row does not open there. TS's rows (`age-encryption`)
//! open here unchanged, and these open there.

use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;

use super::Scope;
use super::age;

/// The sealed plaintext's first line: opening refuses any other framing.
pub const FRAME: &str = "overlord-secret/1";
pub const MAX_VALUE_BYTES: usize = 64 * 1024;
/// A value at least this many characters long gets a hint: its last 4.
const HINT_FROM: usize = 20;
/// `last_read_ts` moves at most once in this many seconds per secret.
const READ_STAMP_SECONDS: i64 = 60;

/// The value cannot be opened: no identity, another key, or framing for another secret. The cause names no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CannotOpen(pub String);

impl std::fmt::Display for CannotOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A name a `${VAR}` and an env var accept: `^[A-Z][A-Z0-9_]{0,63}$`. The refusal never echoes what it was given: a
/// value pasted where the name goes would land in a transcript otherwise.
pub fn valid_name(name: &str) -> Result<&str, Error> {
    let mut bytes = name.bytes();
    let ok = name.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
        && bytes.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(name)
    } else {
        Err(Error::refused(format!(
            "a secret name is A-Z, 0-9 and _, starts with a letter, at most 64 characters; got {} characters",
            name.encode_utf16().count()
        )))
    }
}

/// 1 byte to 64 KiB of UTF-8.
pub fn valid_value(value: &str) -> Result<&str, Error> {
    match value.len() {
        0 => Err(Error::refused("the value is empty")),
        n if n > MAX_VALUE_BYTES => Err(Error::refused(format!(
            "the value is {n} bytes; at most {MAX_VALUE_BYTES}"
        ))),
        _ => Ok(value),
    }
}

/// The last 4 characters of a value of at least 20, else none: enough to tell two values apart, too little to use.
pub fn hint_of(value: &str) -> Option<String> {
    let chars: Vec<char> = value.chars().collect();
    let count = chars.len();
    (count >= HINT_FROM).then(|| chars.iter().skip(count - 4).collect())
}

/// Who acts: the session session (`$OVERLORD_SESSION`), else `user`. Advisory, as every record here.
pub fn actor(env: &Env) -> String {
    env.get("OVERLORD_SESSION").unwrap_or("user").to_owned()
}

/// Epoch seconds, floored: the store's timestamps are whole. The convention is this store's, not the db's: every other
/// timestamp column is a REAL epoch second, and these five — `secrets.set_ts`, `secrets.rotated_ts`,
/// `secrets.last_read_ts`, `secret_tool_grant.granted_ts`, `secret_tool_grant.expires_ts` — are INTEGER, which is
/// what every read here and in `self_service` and `inventory` expects of them (`i64`, and `rusqlite`'s `as_i64`
/// refuses a REAL). `secret_events.ts` and `secret_tool_audit.ts` are INTEGER for the same reason.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "an epoch timestamp, floored: far inside i64"
)]
pub fn whole_seconds(now: f64) -> i64 {
    now.floor() as i64
}

/// One stored row, its value sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRow {
    pub scope: Scope,
    pub name: String,
    pub sealed: Vec<u8>,
    pub hint: Option<String>,
    pub set_ts: i64,
    pub rotated_ts: i64,
    pub last_read_ts: Option<i64>,
}

const COLUMNS: &str = "scope, name, sealed, hint, set_ts, rotated_ts, last_read_ts";

fn stored_row(row: &Row<'_>) -> rusqlite::Result<StoredRow> {
    let scope: String = row.get(0)?;
    Ok(StoredRow {
        // The table's CHECK holds the scope to the two.
        scope: Scope::parse(&scope).unwrap_or(Scope::Perso),
        name: row.get(1)?,
        sealed: row.get(2)?,
        hint: row.get(3)?,
        set_ts: row.get(4)?,
        rotated_ts: row.get(5)?,
        last_read_ts: row.get(6)?,
    })
}

/// What a journal entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Import,
    Set,
    Rotate,
    Delete,
}

impl EventKind {
    pub const fn name(self) -> &'static str {
        match self {
            EventKind::Import => "import",
            EventKind::Set => "set",
            EventKind::Rotate => "rotate",
            EventKind::Delete => "delete",
        }
    }

    fn parse(text: &str) -> EventKind {
        match text {
            "import" => EventKind::Import,
            "rotate" => EventKind::Rotate,
            "delete" => EventKind::Delete,
            _ => EventKind::Set,
        }
    }
}

/// One journal entry, never a value: the hint after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SecretEvent {
    pub scope: String,
    pub name: String,
    pub kind: EventKind,
    pub ts: i64,
    pub by: String,
    pub hint: Option<String>,
}

/// How a value arrives: `set` replaces whatever is stored, `import` only with `overwrite`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutKind {
    Set,
    Import,
}

/// What storing a value did. `Added`: a new row. `Rotated`: a new value over the old. `Unchanged`: the stored value,
/// nothing written. `Differs` / `Unreadable`: an import kept the stored value, which is another one or cannot be
/// opened to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PutOutcome {
    Added,
    Rotated,
    Unchanged,
    Differs,
    Unreadable,
}

/// A change's journal entry (`secret_events`): when, in whole seconds, and who made it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Journal<'a> {
    pub ts: i64,
    pub by: &'a str,
}

/// The store on one db handle, in one environment: its recipient, identity file and actor.
#[derive(Debug, Clone, Copy)]
pub struct SecretStore<'a> {
    db: &'a Db,
    env: &'a Env,
}

impl<'a> SecretStore<'a> {
    pub fn new(db: &'a Db, env: &'a Env) -> SecretStore<'a> {
        SecretStore { db, env }
    }

    /// One value, framed with its scope and name, as one binary age file to the recipient.
    pub fn seal(&self, scope: Scope, name: &str, value: &str) -> Result<Vec<u8>, Error> {
        let to = age::recipient(self.env)?;
        age::seal_to(&to, format!("{FRAME}\n{scope}\n{name}\n{value}").as_bytes())
    }

    /// A row's value, checked against the scope and name it is stored under.
    pub fn open(&self, row: &StoredRow) -> Result<String, CannotOpen> {
        let keys =
            age::identities(self.env, None).map_err(|e| CannotOpen(e.message().to_owned()))?;
        let plain = age::open_with(&keys, &row.sealed)
            .map_err(|e| CannotOpen(format!("not sealed to this key ({})", e.0)))?;
        let plain = String::from_utf8_lossy(&plain);
        let head = format!("{FRAME}\n{}\n{}\n", row.scope, row.name);
        plain
            .strip_prefix(&head)
            .map(str::to_owned)
            .ok_or_else(|| CannotOpen("sealed for another secret".to_owned()))
    }

    /// Every stored secret, `perso` before `work`, by name; one scope's when given.
    pub fn stored(&self, scope: Option<Scope>) -> Result<Vec<StoredRow>, Error> {
        let conn = self.db.conn();
        let rows = match scope {
            None => conn
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM secrets ORDER BY scope, name"
                ))?
                .query_map([], stored_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            Some(scope) => conn
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM secrets WHERE scope=? ORDER BY name"
                ))?
                .query_map([scope.name()], stored_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(rows)
    }

    pub fn stored_one(&self, scope: Scope, name: &str) -> Result<Option<StoredRow>, Error> {
        Ok(self
            .db
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM secrets WHERE scope=? AND name=?"),
                [scope.name(), name],
                stored_row,
            )
            .optional()?)
    }

    fn record(
        conn: &rusqlite::Connection,
        (scope, name): (Scope, &str),
        kind: EventKind,
        hint: Option<&str>,
        journal: Journal<'_>,
    ) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO secret_events (scope, name, kind, ts, by, hint) VALUES (?, ?, ?, ?, ?, ?)",
            params![
                scope.name(),
                name,
                kind.name(),
                journal.ts,
                journal.by,
                hint
            ],
        )?;
        Ok(())
    }

    /// Write one sealed value and its event in one transaction. Whether the row exists is read inside it, so a write
    /// racing another `put` or a `remove` still stores its value and journals what it really did.
    fn write(
        &self,
        scope: Scope,
        name: &str,
        sealed: &[u8],
        hint: Option<&str>,
        ts: i64,
        kind: PutKind,
    ) -> Result<PutOutcome, Error> {
        let by = actor(self.env);
        let journal = Journal { ts, by: &by };
        self.db.tx(|conn| {
            Ok::<_, Error>(Self::write_on(
                conn,
                (scope, name),
                sealed,
                hint,
                kind,
                journal,
            )?)
        })
    }

    /// [`Self::write`] of `target` on a connection already inside a transaction, journalled as `journal` says.
    pub(super) fn write_on(
        conn: &rusqlite::Connection,
        target: (Scope, &str),
        sealed: &[u8],
        hint: Option<&str>,
        kind: PutKind,
        journal: Journal<'_>,
    ) -> rusqlite::Result<PutOutcome> {
        let (scope, name) = target;
        let ts = journal.ts;
        let had = conn.execute(
            "UPDATE secrets SET sealed=?, hint=?, rotated_ts=? WHERE scope=? AND name=?",
            params![sealed, hint, ts, scope.name(), name],
        )? > 0;
        if !had {
            conn.execute(
                &format!("INSERT INTO secrets ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, NULL)"),
                params![scope.name(), name, sealed, hint, ts, ts],
            )?;
        }
        let event = match (had, kind) {
            (true, _) => EventKind::Rotate,
            (false, PutKind::Set) => EventKind::Set,
            (false, PutKind::Import) => EventKind::Import,
        };
        Self::record(conn, target, event, hint, journal)?;
        Ok(if had {
            PutOutcome::Rotated
        } else {
            PutOutcome::Added
        })
    }

    /// Store one value: sealed and compared with the stored one first, then written with its event. A `set` replaces
    /// whatever is stored, an `import` only with `overwrite`.
    pub fn put(
        &self,
        scope: Scope,
        name: &str,
        value: &str,
        now: f64,
        kind: PutKind,
        overwrite: bool,
    ) -> Result<PutOutcome, Error> {
        valid_name(name)?;
        valid_value(value)?;
        let ts = whole_seconds(now);
        let hint = hint_of(value);
        if let Some(existing) = self.stored_one(scope, name)? {
            let current = self.open(&existing).ok();
            if current.as_deref() == Some(value) {
                return Ok(PutOutcome::Unchanged);
            }
            if kind == PutKind::Import && !overwrite {
                return Ok(if current.is_none() {
                    PutOutcome::Unreadable
                } else {
                    PutOutcome::Differs
                });
            }
        }
        let sealed = self.seal(scope, name, value)?;
        self.write(scope, name, &sealed, hint.as_deref(), ts, kind)
    }

    /// Delete one secret, keeping its events; false when it is not stored.
    pub fn remove(&self, scope: Scope, name: &str, now: f64) -> Result<bool, Error> {
        let by = actor(self.env);
        let journal = Journal {
            ts: whole_seconds(now),
            by: &by,
        };
        self.db
            .tx(|conn| Ok::<_, Error>(Self::remove_on(conn, (scope, name), journal)?))
    }

    /// [`Self::remove`] of `target` on a connection already inside a transaction, journalled as `journal` says.
    pub(super) fn remove_on(
        conn: &rusqlite::Connection,
        target: (Scope, &str),
        journal: Journal<'_>,
    ) -> rusqlite::Result<bool> {
        let (scope, name) = target;
        let gone = conn.execute(
            "DELETE FROM secrets WHERE scope=? AND name=?",
            [scope.name(), name],
        )? > 0;
        if gone {
            Self::record(conn, target, EventKind::Delete, None, journal)?;
        }
        Ok(gone)
    }

    /// The journal, newest first, narrowed to a scope and a name when given.
    pub fn events(
        &self,
        scope: Option<Scope>,
        name: Option<&str>,
    ) -> Result<Vec<SecretEvent>, Error> {
        let mut clauses = Vec::new();
        let mut values: Vec<&str> = Vec::new();
        if let Some(scope) = scope {
            clauses.push("scope=?");
            values.push(scope.name());
        }
        if let Some(name) = name {
            clauses.push("name=?");
            values.push(name);
        }
        let filter = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        let mut stmt = self.db.conn().prepare(&format!(
            "SELECT scope, name, kind, ts, by, hint FROM secret_events{filter} ORDER BY ts DESC, id DESC"
        ))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(values), |r| {
                Ok(SecretEvent {
                    scope: r.get(0)?,
                    name: r.get(1)?,
                    kind: EventKind::parse(&r.get::<_, String>(2)?),
                    ts: r.get(3)?,
                    by: r.get(4)?,
                    hint: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Stamp a read, at most once a minute per secret, best effort. `get` runs inside an MCP header command at each
    /// connect and the connection waits 10 s on a lock, so this handle stops waiting first: a busy db neither fails
    /// nor delays a read. Call it last on a handle about to close.
    pub fn mark_read(&self, scope: Scope, name: &str, now: f64) {
        let ts = whole_seconds(now);
        let conn = self.db.conn();
        // Advisory: a locked db keeps the old stamp.
        let _ = conn.busy_timeout(std::time::Duration::ZERO);
        let _ = conn.execute(
            "UPDATE secrets SET last_read_ts=? WHERE scope=? AND name=? AND (last_read_ts IS NULL OR last_read_ts<=?)",
            params![ts, scope.name(), name, ts - READ_STAMP_SECONDS],
        );
    }
}

/// `perso/NAME`: a secret's place in messages, never its value.
pub fn place(scope: Scope, name: &str) -> String {
    format!("{scope}/{name}")
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::Env;
    use overlord_db::testdb;

    use super::{EventKind, PutKind, PutOutcome, SecretStore};
    use crate::secrets::Scope;
    use crate::secrets::age::tests::Keys;

    const T0: f64 = 1_800_000_000.0;

    fn kinds(store: &SecretStore<'_>, name: &str) -> Vec<EventKind> {
        store
            .events(Some(Scope::Perso), Some(name))
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect()
    }

    #[test]
    fn two_writes_to_one_new_name_both_land_and_both_are_journalled() {
        let keys = Keys::new();
        let db = testdb();
        let store = SecretStore::new(&db, &keys.env);
        // Both sealed before either reaches its transaction, as two `put`s that both read "no row".
        let one = store.seal(Scope::Perso, "NEW", "racer-one").unwrap();
        let two = store.seal(Scope::Perso, "NEW", "racer-two").unwrap();
        let a = store
            .write(Scope::Perso, "NEW", &one, None, 1_800_000_000, PutKind::Set)
            .unwrap();
        let b = store
            .write(Scope::Perso, "NEW", &two, None, 1_800_000_000, PutKind::Set)
            .unwrap();
        assert_eq!((a, b), (PutOutcome::Added, PutOutcome::Rotated));
        assert_eq!(kinds(&store, "NEW"), [EventKind::Rotate, EventKind::Set]);
        let row = store.stored_one(Scope::Perso, "NEW").unwrap().unwrap();
        assert_eq!(store.open(&row).unwrap(), "racer-two");
    }

    #[test]
    fn a_rotation_racing_a_remove_stores_its_value_and_journals_a_set() {
        let keys = Keys::new();
        let db = testdb();
        let store = SecretStore::new(&db, &keys.env);
        store
            .put(Scope::Perso, "BAR", "before", T0, PutKind::Set, false)
            .unwrap();
        // The rotation sealed its value while the row was there; the remove lands before its write.
        let sealed = store.seal(Scope::Perso, "BAR", "after").unwrap();
        assert!(store.remove(Scope::Perso, "BAR", T0 + 5.0).unwrap());
        let outcome = store
            .write(
                Scope::Perso,
                "BAR",
                &sealed,
                None,
                1_800_000_010,
                PutKind::Set,
            )
            .unwrap();
        assert_eq!(outcome, PutOutcome::Added);
        let row = store.stored_one(Scope::Perso, "BAR").unwrap().unwrap();
        assert_eq!(store.open(&row).unwrap(), "after");
        assert_eq!(
            kinds(&store, "BAR"),
            [EventKind::Set, EventKind::Delete, EventKind::Set]
        );
    }

    #[test]
    fn an_unset_environment_with_no_key_refuses_to_seal() {
        let db = testdb();
        let env = Env::empty().with("HOME", "/nonexistent");
        let store = SecretStore::new(&db, &env);
        let e = store.seal(Scope::Perso, "FOO", "x").unwrap_err();
        assert!(e.message().starts_with("no backup recipient"), "{e:?}");
    }
}
