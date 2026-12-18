//! A task that waits on another task (spec 2b, `docs/specs/2026-12-17-agent-idleness.md`): one `task_deps` row per
//! (waiter, target) pair, open while `resolved_ts` is null. The open rows are the dependency graph. A link is a Blockers
//! entry like a card: `card_id` is its `B<n>`, from the cards' own sequence ([`blockers::next_card_id`]), new each time
//! the pair is declared. Every write publishes [`DaemonEvent::BlockerMoved`].

use std::collections::{HashMap, VecDeque};

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Row, params};

use crate::daemon::events::{DaemonEvent, publish};
use crate::store::blockers;
use crate::store::tickets::record_of;

/// One link: `slug` waits on `on_slug` because `reason`.
#[derive(Debug, Clone, PartialEq)]
pub struct DepRow {
    /// Its `B<n>` as the Blockers list shows it.
    pub card_id: i64,
    pub slug: String,
    pub on_slug: String,
    pub reason: String,
    pub declared_by: String,
    pub declared_ts: f64,
    pub resolved_ts: Option<f64>,
    pub resolved_by: Option<String>,
    /// Why it ended when someone ended it by hand (`cleared`, `cleared: <reason>`); none while open or when its task closed.
    pub outcome: Option<String>,
    pub woken_ts: Option<f64>,
}

const COLUMNS: &str = "card_id, slug, on_slug, reason, declared_by, declared_ts, resolved_ts, resolved_by, outcome, woken_ts";

fn row_of(r: &Row<'_>) -> rusqlite::Result<DepRow> {
    Ok(DepRow {
        card_id: r.get(0)?,
        slug: r.get(1)?,
        on_slug: r.get(2)?,
        reason: r.get(3)?,
        declared_by: r.get(4)?,
        declared_ts: r.get(5)?,
        resolved_ts: r.get(6)?,
        resolved_by: r.get(7)?,
        outcome: r.get(8)?,
        woken_ts: r.get(9)?,
    })
}

/// The path of open links from `from` to `to`, both ends included, if one exists.
fn path(db: &Db, key: &str, from: &str, to: &str) -> Result<Option<Vec<String>>, Error> {
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    for d in open_all(db, key)? {
        edges.entry(d.slug).or_default().push(d.on_slug);
    }
    let mut came: HashMap<&str, &str> = HashMap::new();
    let mut queue: VecDeque<&str> = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        if at == to {
            let mut out = vec![at.to_owned()];
            let mut cur = at;
            while let Some(prev) = came.get(cur) {
                out.push((*prev).to_owned());
                cur = prev;
            }
            out.reverse();
            return Ok(Some(out));
        }
        for next in edges.get(at).into_iter().flatten() {
            if next != from && !came.contains_key(next.as_str()) {
                came.insert(next, at);
                queue.push_back(next);
            }
        }
    }
    Ok(None)
}

/// Record that `slug` waits on `on_slug`. Refused: itself, an unknown or closed task on either side, an open duplicate,
/// and a link that closes a cycle (the refusal names the path). Declaring a resolved pair again reopens it.
pub fn declare(
    db: &Db,
    key: &str,
    slug: &str,
    on_slug: &str,
    reason: &str,
    by: &str,
    now: f64,
) -> Result<DepRow, Error> {
    if slug == on_slug {
        return Err(Error::refused(format!(
            "{slug} cannot wait on itself: name another task with --on"
        )));
    }
    if reason.trim().is_empty() {
        return Err(Error::refused(
            "a link needs a --reason: one sentence saying why the wait holds".to_owned(),
        ));
    }
    // The checks read inside the write transaction: another process cannot commit a duplicate or the opposite link
    // between them and the insert.
    let card_id = db.tx(|conn| -> Result<i64, Error> {
        for s in [slug, on_slug] {
            if !record_of(db, key, s)?.is_open() {
                return Err(Error::refused(format!(
                    "{s} is closed: a closed task never reopens, so a link to it never resolves. Wait on an open task, or on nothing"
                )));
            }
        }
        if open_of(db, key, slug)?.iter().any(|d| d.on_slug == on_slug) {
            return Err(Error::refused(format!(
                "{slug} already waits on {on_slug}: clear that link first to change its reason"
            )));
        }
        if let Some(back) = path(db, key, on_slug, slug)? {
            let mut cycle = back;
            cycle.push(on_slug.to_owned());
            return Err(Error::refused(format!(
                "that link closes a cycle, {}: two tasks cannot wait on each other. Clear one of those links, or wait on another task",
                cycle.join(" → ")
            )));
        }
        let card_id = blockers::next_card_id(conn)?;
        conn.execute(
            "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (workspace, slug, on_slug) DO UPDATE SET
               reason=?4, declared_by=?5, declared_ts=?6, card_id=?7,
               resolved_ts=NULL, resolved_by=NULL, outcome=NULL, woken_ts=NULL",
            params![key, slug, on_slug, reason, by, now, card_id],
        )?;
        Ok(card_id)
    })?;
    publish(db, DaemonEvent::BlockerMoved);
    Ok(DepRow {
        card_id,
        slug: slug.to_owned(),
        on_slug: on_slug.to_owned(),
        reason: reason.to_owned(),
        declared_by: by.to_owned(),
        declared_ts: now,
        resolved_ts: None,
        resolved_by: None,
        outcome: None,
        woken_ts: None,
    })
}

/// Resolve the open link `slug` → `on_slug`, by `by` (`done:<on_slug>`, `unmerged:<on_slug>`, a session or `user`).
/// False when no such open link exists.
pub fn resolve(
    db: &Db,
    key: &str,
    slug: &str,
    on_slug: &str,
    by: &str,
    now: f64,
) -> Result<bool, Error> {
    let n = db.tx(|conn| {
        conn.execute(
            "UPDATE task_deps SET resolved_ts=?4, resolved_by=?5
             WHERE workspace=?1 AND slug=?2 AND on_slug=?3 AND resolved_ts IS NULL",
            params![key, slug, on_slug, now, by],
        )
    })?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(n > 0)
}

/// End the open link numbered `card_id` by hand, by `by` (a session or `user`), saying why in `outcome`. False when no
/// such open link exists.
pub fn clear_card(
    db: &Db,
    key: &str,
    card_id: i64,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<bool, Error> {
    let n = db.tx(|conn| {
        conn.execute(
            "UPDATE task_deps SET resolved_ts=?3, resolved_by=?4, outcome=?5
             WHERE workspace=?1 AND card_id=?2 AND resolved_ts IS NULL",
            params![key, card_id, now, by, outcome],
        )
    })?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(n > 0)
}

/// The link numbered `card_id`, open or ended.
pub fn by_card(db: &Db, key: &str, card_id: i64) -> Result<Option<DepRow>, Error> {
    use rusqlite::OptionalExtension as _;
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM task_deps WHERE workspace=?1 AND card_id=?2"),
            params![key, card_id],
            row_of,
        )
        .optional()?)
}

fn select(db: &Db, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<DepRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM task_deps WHERE workspace=?1 AND resolved_ts IS NULL {filter}
         ORDER BY declared_ts, slug, on_slug"
    ))?;
    Ok(stmt
        .query_map(args, row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The open links `slug` holds (what it waits on), oldest first.
pub fn open_of(db: &Db, key: &str, slug: &str) -> Result<Vec<DepRow>, Error> {
    select(db, "AND slug=?2", &[&key, &slug])
}

/// The open links that wait on `on_slug`, oldest first.
pub fn waiting_on(db: &Db, key: &str, on_slug: &str) -> Result<Vec<DepRow>, Error> {
    select(db, "AND on_slug=?2", &[&key, &on_slug])
}

/// Every open link of the workspace, oldest first.
pub fn open_all(db: &Db, key: &str) -> Result<Vec<DepRow>, Error> {
    select(db, "", &[&key])
}

/// Note that the waiter was told its link resolved. A no-op on an open link.
pub fn mark_woken(db: &Db, key: &str, slug: &str, on_slug: &str, now: f64) -> Result<(), Error> {
    let n = db.tx(|conn| {
        conn.execute(
            "UPDATE task_deps SET woken_ts=?4
             WHERE workspace=?1 AND slug=?2 AND on_slug=?3 AND resolved_ts IS NOT NULL",
            params![key, slug, on_slug, now],
        )
    })?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;

    const KEY: &str = "/test/deps";
    const T0: f64 = 1_800_000_000.0;

    fn world(slugs: &[&str]) -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        for s in slugs {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, created_ts) VALUES (?, ?, ?)",
                    params![KEY, s, T0],
                )
                .unwrap();
        }
        db
    }

    #[test]
    fn a_declared_link_is_open_for_its_waiter_and_its_target() {
        let db = world(&["a", "b"]);
        let d = declare(&db, KEY, "a", "b", "b ships the API", "Ada", T0).unwrap();
        assert_eq!((d.slug.as_str(), d.on_slug.as_str()), ("a", "b"));
        assert_eq!(open_of(&db, KEY, "a").unwrap().len(), 1);
        assert_eq!(waiting_on(&db, KEY, "b").unwrap()[0].slug, "a");
        assert_eq!(open_of(&db, KEY, "b").unwrap().len(), 0);
        assert_eq!(open_all(&db, KEY).unwrap().len(), 1);
    }

    #[test]
    fn a_link_to_itself_a_missing_a_closed_task_or_a_duplicate_is_refused() {
        let db = world(&["a", "b", "c"]);
        let own = declare(&db, KEY, "a", "a", "x", "Ada", T0).unwrap_err();
        assert!(own.message().contains("cannot wait on itself"));
        assert!(declare(&db, KEY, "a", "nope", "x", "Ada", T0).is_err());
        db.conn()
            .execute("UPDATE subjects SET closed_ts=1 WHERE slug='c'", [])
            .unwrap();
        let closed = declare(&db, KEY, "a", "c", "x", "Ada", T0).unwrap_err();
        assert!(
            closed.message().contains("c is closed"),
            "{}",
            closed.message()
        );
        declare(&db, KEY, "a", "b", "x", "Ada", T0).unwrap();
        let twice = declare(&db, KEY, "a", "b", "y", "Ada", T0).unwrap_err();
        assert!(twice.message().contains("already waits"));
    }

    #[test]
    fn a_link_that_closes_a_cycle_is_refused_naming_the_path() {
        let db = world(&["a", "b", "c"]);
        declare(&db, KEY, "a", "b", "x", "Ada", T0).unwrap();
        let back = declare(&db, KEY, "b", "a", "x", "Bo", T0).unwrap_err();
        assert!(back.message().contains("a → b → a"), "{}", back.message());
        declare(&db, KEY, "b", "c", "x", "Bo", T0).unwrap();
        let long = declare(&db, KEY, "c", "a", "x", "Cy", T0).unwrap_err();
        assert!(
            long.message().contains("a → b → c → a"),
            "{}",
            long.message()
        );
    }

    #[test]
    fn resolving_closes_the_link_and_declaring_it_again_reopens_it_cleared() {
        let db = world(&["a", "b"]);
        declare(&db, KEY, "a", "b", "x", "Ada", T0).unwrap();
        mark_woken(&db, KEY, "a", "b", T0 + 1.0).unwrap();
        assert_eq!(
            open_of(&db, KEY, "a").unwrap()[0].woken_ts,
            None,
            "an open link is never woken"
        );
        assert!(resolve(&db, KEY, "a", "b", "done:b", T0 + 5.0).unwrap());
        assert!(!resolve(&db, KEY, "a", "b", "user", T0 + 6.0).unwrap());
        assert_eq!(open_all(&db, KEY).unwrap().len(), 0);
        mark_woken(&db, KEY, "a", "b", T0 + 7.0).unwrap();
        let again = declare(&db, KEY, "a", "b", "new reason", "Ada", T0 + 10.0).unwrap();
        assert_eq!(again.reason, "new reason");
        let row = &open_of(&db, KEY, "a").unwrap()[0];
        assert_eq!(row.declared_ts, T0 + 10.0);
        assert_eq!(
            (row.resolved_ts, row.resolved_by.as_deref(), row.woken_ts),
            (None, None, None)
        );
    }
}
