//! A task that waits on another task (spec 2b, `docs/specs/2026-12-17-agent-idleness.md`): one `task_deps` row per
//! (waiter, target) pair, open while `resolved_ts` is null. Open links and exact `ticket-closed` watches between open
//! tickets share the hard wait graph with queued start gates, not their settlement rules. A link is a Blockers
//! entry like a card: `card_id` is its `B<n>`, new each time the pair is declared ([`blockers::next_card_id`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::conditions::watch::{TICKET_CLOSED_CARD, ticket_closed_target};
use crate::daemon::events::{DaemonEvent, publish};
use crate::store::blockers;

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

fn ticket_open(conn: &Connection, key: &str, slug: &str) -> rusqlite::Result<Option<bool>> {
    conn.prepare_cached("SELECT closed_ts IS NULL FROM subjects WHERE workspace=?1 AND slug=?2")?
        .query_row([key, slug], |r| r.get(0))
        .optional()
}

// `g` prevents `s` from consuming a pending start. Earlier pending tickets must go first; a ticket
// with no pending brief occupies the session even when it was handed out of order. Every matching
// sibling must leave before `s` can start, not just the first one (whose closure must not create an edge).
macro_rules! prevents_start_sql {
    () => {
        "g.workspace=s.workspace AND g.session=s.session AND g.closed_ts IS NULL AND g.slug<>s.slug
         AND ((g.created_ts, g.slug)<(s.created_ts, s.slug) OR g.pending_brief IS NULL)"
    };
}
pub(crate) use prevents_start_sql;

#[derive(Debug)]
struct StartGate {
    queued: String,
    ahead: String,
}

fn gate_row(row: &Row<'_>) -> rusqlite::Result<StartGate> {
    Ok(StartGate {
        queued: row.get(0)?,
        ahead: row.get(1)?,
    })
}

// A pending ticket waits for its previous pending sibling. The first pending ticket waits for
// all running siblings. These are all real gates in `prevents_start_sql`; their transitive
// paths cover every omitted gate, without storing a quadratic number of pairs for a long queue.
fn queue_edges(
    conn: &Connection,
    key: &str,
    session: Option<&str>,
) -> Result<Vec<StartGate>, Error> {
    let mut stmt = conn.prepare_cached(
        "WITH pending AS (
             SELECT slug, session, lag(slug) OVER (PARTITION BY session ORDER BY created_ts, slug) AS prior
               FROM subjects
              WHERE workspace=?1 AND session IS NOT NULL AND closed_ts IS NULL AND pending_brief IS NOT NULL
                AND (?2 IS NULL OR session=?2)
         )
         SELECT slug, prior FROM pending WHERE prior IS NOT NULL
         UNION ALL
         SELECT p.slug, g.slug FROM pending p JOIN subjects g ON g.workspace=?1 AND g.session=p.session
           WHERE p.prior IS NULL AND g.closed_ts IS NULL AND g.pending_brief IS NULL
         ORDER BY 1, 2",
    )?;
    Ok(stmt
        .query_map(params![key, session], gate_row)?
        .collect::<rusqlite::Result<_>>()?)
}

fn incident_gates(conn: &Connection, key: &str, slug: &str) -> Result<Vec<StartGate>, Error> {
    let mut stmt = conn.prepare_cached(concat!(
        "SELECT s.slug, g.slug FROM subjects s JOIN subjects g ON ",
        prevents_start_sql!(),
        " WHERE s.workspace=?1 AND s.slug=?2 AND s.closed_ts IS NULL AND s.pending_brief IS NOT NULL
          UNION ALL
          SELECT s.slug, g.slug FROM subjects g JOIN subjects s ON ",
        prevents_start_sql!(),
        " WHERE g.workspace=?1 AND g.slug=?2 AND s.closed_ts IS NULL AND s.pending_brief IS NOT NULL"
    ))?;
    Ok(stmt
        .query_map([key, slug], gate_row)?
        .collect::<rusqlite::Result<_>>()?)
}

fn queued_cycle(cycle: &[&str]) -> Error {
    Error::refused(format!(
        "that queued start closes a cycle, {}: clear one of those waits or use a different session",
        cycle.join(" → ")
    ))
}

/// All incident gates at a new assignment are new. Check them with at most one traversal in each
/// direction from that ticket, even when it joined a long queue.
pub(super) fn check_new_assignment(conn: &Connection, key: &str, slug: &str) -> Result<(), Error> {
    let gates = incident_gates(conn, key, slug)?;
    if gates.is_empty() {
        return Ok(());
    }
    let graph = HardWaits::read(conn, key)?;
    let mut ahead = HashSet::new();
    let mut queued = HashSet::new();
    for gate in &gates {
        if gate.queued == slug {
            ahead.insert(gate.ahead.as_str());
        } else {
            queued.insert(gate.queued.as_str());
        }
    }
    if !queued.is_empty()
        && let Some(mut cycle) = graph.path_to(slug, |at| queued.contains(at))
    {
        cycle.push(slug);
        return Err(queued_cycle(&cycle));
    }
    if !ahead.is_empty() {
        let mut reverse = graph.reverse();
        // Keep witnesses stable even though the forward map hashes its keys.
        for sources in reverse.values_mut() {
            sources.sort_unstable();
        }
        if let Some(mut path) = find_path(
            slug,
            |at| ahead.contains(at),
            |at| reverse.get(at).into_iter().flatten().copied(),
        ) {
            path.reverse();
            if let Some(ahead) = path.first().copied() {
                path.push(ahead);
                return Err(queued_cycle(&path));
            }
        }
    }
    Ok(())
}

/// Renaming a session can combine two queues. A cycle that wasn't already present must contain an
/// edge between those queues. In the compact graph, same-queue edges were already real before the rename.
pub(super) fn check_combined_queue(
    conn: &Connection,
    key: &str,
    session: &str,
    moved: &HashSet<String>,
) -> Result<(), Error> {
    let edges = queue_edges(conn, key, Some(session))?;
    let mut cross = edges
        .iter()
        .filter(|g| moved.contains(&g.queued) != moved.contains(&g.ahead));
    let Some(first) = cross.next() else {
        return Ok(());
    };
    let graph = HardWaits::read(conn, key)?;
    let components = graph.components();
    if let Some(gate) = std::iter::once(first).chain(cross).find(|gate| {
        components
            .get(gate.queued.as_str())
            .is_some_and(|id| components.get(gate.ahead.as_str()) == Some(id))
    }) && let Some(cycle) = graph.cycle(&gate.queued, &gate.ahead)
    {
        return Err(queued_cycle(&cycle));
    }
    Ok(())
}

struct HardWaits(HashMap<String, Vec<String>>);

impl HardWaits {
    fn read(conn: &Connection, key: &str) -> Result<Self, Error> {
        let mut stmt = conn.prepare(
            "SELECT d.slug AS src, d.on_slug AS dest, 0 AS watch, d.declared_ts AS since
         FROM task_deps d
         JOIN subjects s ON s.workspace=d.workspace AND s.slug=d.slug AND s.closed_ts IS NULL
         JOIN subjects t ON t.workspace=d.workspace AND t.slug=d.on_slug AND t.closed_ts IS NULL
         WHERE d.workspace=?1 AND d.resolved_ts IS NULL
         UNION ALL
         SELECT b.slug, b.target, 1, b.raised_ts
         FROM blockers b
         JOIN subjects s ON s.workspace=b.workspace AND s.slug=b.slug AND s.closed_ts IS NULL
         WHERE b.workspace=?1 AND b.cleared_ts IS NULL AND b.kind IN ('wait', 'parked')
           AND b.name=?2 AND b.target IS NOT NULL
         ORDER BY since, src, dest",
        )?;
        let mut rows = stmt.query([key, TICKET_CLOSED_CARD])?;
        let mut edges: HashMap<String, Vec<String>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let target = row.get::<_, String>(1)?;
            let target = if row.get::<_, bool>(2)? {
                let Some(target) = ticket_closed_target(Some(&target)) else {
                    continue;
                };
                if ticket_open(conn, key, &target)? != Some(true) {
                    continue;
                }
                target
            } else {
                target
            };
            edges.entry(row.get(0)?).or_default().push(target);
        }
        for StartGate { queued, ahead } in queue_edges(conn, key, None)? {
            edges.entry(queued).or_default().push(ahead);
        }
        Ok(Self(edges))
    }

    fn reverse(&self) -> HashMap<&str, Vec<&str>> {
        let mut reverse: HashMap<&str, Vec<&str>> = HashMap::new();
        for (src, targets) in &self.0 {
            for target in targets {
                reverse.entry(target).or_default().push(src);
            }
        }
        reverse
    }

    /// Strongly connected components in two iterative passes: finish the forward DFS,
    /// then visit the reverse graph in decreasing finish order. No per-gate traversal.
    fn components(&self) -> HashMap<&str, usize> {
        let mut seen = HashSet::new();
        let mut finished = Vec::new();
        let mut stack = Vec::new();
        for slug in self.0.keys() {
            stack.push((slug.as_str(), false));
            while let Some((at, exit)) = stack.pop() {
                if exit {
                    finished.push(at);
                } else if seen.insert(at) {
                    stack.push((at, true));
                    stack.extend(
                        self.0
                            .get(at)
                            .into_iter()
                            .flatten()
                            .map(|next| (next.as_str(), false)),
                    );
                }
            }
        }

        let reverse = self.reverse();
        let mut components = HashMap::new();
        let mut pending = Vec::new();
        for (id, root) in finished.into_iter().rev().enumerate() {
            pending.push(root);
            while let Some(at) = pending.pop() {
                if let Entry::Vacant(slot) = components.entry(at) {
                    slot.insert(id);
                    pending.extend(reverse.get(at).into_iter().flatten().copied());
                }
            }
        }
        components
    }

    fn path_to<'a>(&'a self, from: &'a str, goal: impl Fn(&str) -> bool) -> Option<Vec<&'a str>> {
        find_path(from, goal, |at| {
            self.0.get(at).into_iter().flatten().map(String::as_str)
        })
    }

    /// The actual reverse path, followed by the proposed edge from `src` to `dest`.
    fn cycle<'a>(&'a self, src: &str, dest: &'a str) -> Option<Vec<&'a str>> {
        let mut path = self.path_to(dest, |at| at == src)?;
        path.push(dest);
        Some(path)
    }
}

fn find_path<'a, I: Iterator<Item = &'a str>>(
    from: &'a str,
    goal: impl Fn(&str) -> bool,
    neighbors: impl Fn(&'a str) -> I,
) -> Option<Vec<&'a str>> {
    let mut came: HashMap<&str, &str> = HashMap::new();
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        if goal(at) {
            let mut out = vec![at];
            let mut cur = at;
            while let Some(prev) = came.get(cur) {
                out.push(prev);
                cur = prev;
            }
            out.reverse();
            return Some(out);
        }
        for next in neighbors(at) {
            if next != from
                && let Entry::Vacant(slot) = came.entry(next)
            {
                slot.insert(at);
                queue.push_back(next);
            }
        }
    }
    None
}

fn reject_self(slug: &str, target: &str, instead: &str) -> Result<(), Error> {
    if slug == target {
        return Err(Error::refused(format!(
            "{slug} cannot wait on itself: {instead} ({slug} → {slug})"
        )));
    }
    Ok(())
}

fn reject_cycle(conn: &Connection, key: &str, slug: &str, target: &str) -> Result<(), Error> {
    if let Some(cycle) = HardWaits::read(conn, key)?.cycle(slug, target) {
        return Err(Error::refused(format!(
            "that wait closes a cycle, {}: tasks cannot wait on each other. Clear one of those waits, or wait on another task",
            cycle.join(" → ")
        )));
    }
    Ok(())
}

/// Recheck both endpoints after the first evaluation, in the transaction inserting a new watched card.
pub(super) fn check_watched_ticket(
    conn: &Connection,
    key: &str,
    slug: &str,
    target: &str,
) -> Result<(), Error> {
    reject_self(slug, target, "name another ticket")?;
    for s in [slug, target] {
        match ticket_open(conn, key, s)? {
            Some(true) => {}
            Some(false) => {
                return Err(Error::refused(format!("{s} is closed: no hold was added")));
            }
            None => {
                return Err(Error::refused(format!(
                    "no subject {} in workspace {}: no hold was added",
                    repr(s),
                    repr(key)
                )));
            }
        }
    }
    reject_cycle(conn, key, slug, target)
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
    reject_self(slug, on_slug, "name another task with --on")?;
    if reason.trim().is_empty() {
        return Err(Error::refused(
            "a link needs a --reason: one sentence saying why the wait holds".to_owned(),
        ));
    }
    // Neither an endpoint closing nor a concurrent edge can slip between validation and the insert.
    let card_id = db.tx(|conn| -> Result<i64, Error> {
        for s in [slug, on_slug] {
            match ticket_open(conn, key, s)? {
                Some(true) => {}
                Some(false) => {
                    return Err(Error::refused(format!(
                        "{s} is closed: a closed task never reopens, so a link to it never resolves. Wait on an open task, or on nothing"
                    )));
                }
                None => {
                    return Err(Error::refused(format!(
                        "no subject {} in workspace {}",
                        repr(s),
                        repr(key)
                    )));
                }
            }
        }
        let duplicate: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_deps
             WHERE workspace=?1 AND slug=?2 AND on_slug=?3 AND resolved_ts IS NULL)",
            [key, slug, on_slug],
            |r| r.get(0),
        )?;
        if duplicate {
            return Err(Error::refused(format!(
                "{slug} already waits on {on_slug}: clear that link first to change its reason"
            )));
        }
        reject_cycle(conn, key, slug, on_slug)?;
        let card_id = blockers::next_card_id(conn)?;
        conn.execute(
            "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (workspace, slug, on_slug) DO UPDATE SET
               reason=?4, declared_by=?5, declared_ts=?6, card_id=?7,
               resolved_ts=NULL, resolved_by=NULL, outcome=NULL, woken_ts=NULL, woken_incarnation=NULL, woken_epoch=NULL",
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

/// End this exact open declaration inside the caller's transaction, after it has authorized the clear.
pub(crate) fn clear_card_on(
    conn: &Connection,
    key: &str,
    card_id: i64,
    by: &str,
    outcome: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    Ok(conn.execute(
        "UPDATE task_deps SET resolved_ts=?3, resolved_by=?4, outcome=?5
         WHERE workspace=?1 AND card_id=?2 AND resolved_ts IS NULL",
        params![key, card_id, now, by, outcome],
    )? > 0)
}

/// Find the exact open declaration for a pair in the transaction that will clear it.
pub(crate) fn open_pair(
    conn: &Connection,
    key: &str,
    slug: &str,
    on_slug: &str,
) -> Result<Option<DepRow>, Error> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM task_deps
                 WHERE workspace=?1 AND slug=?2 AND on_slug=?3 AND resolved_ts IS NULL"
            ),
            params![key, slug, on_slug],
            row_of,
        )
        .optional()?)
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

    mod fifo_tests {
        include!("task_deps/fifo_tests.rs");
    }

    const KEY: &str = "/test/deps";
    const T0: f64 = 1_800_000_000.0;

    fn seed(db: &Db, key: &str, slugs: &[&str]) {
        init_workspace(db, key, "Lead", T0, &WorkspaceFields::default()).unwrap();
        for s in slugs {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, created_ts) VALUES (?, ?, ?)",
                    params![key, s, T0],
                )
                .unwrap();
        }
    }

    fn world(slugs: &[&str]) -> Db {
        let db = testdb();
        seed(&db, KEY, slugs);
        db
    }

    use blockers::{BlockerKind, NewBlocker};

    #[derive(Debug, Clone, Copy)]
    enum Edge {
        Dep,
        Wait,
        Park,
    }

    impl Edge {
        const ALL: [Self; 3] = [Self::Dep, Self::Wait, Self::Park];

        fn add(self, db: &Db, key: &str, from: &str, to: &str) -> Result<(i64, bool), Error> {
            let kind = match self {
                Self::Dep => {
                    return declare(db, key, from, to, "needs it", "Ada", T0)
                        .map(|row| (row.card_id, true));
                }
                Self::Wait => BlockerKind::Wait,
                Self::Park => BlockerKind::Parked,
            };
            raise_card(
                db,
                key,
                from,
                kind,
                "probe:ticket-closed",
                &serde_json::json!({"ticket": to}).to_string(),
            )
        }
    }

    fn raise_card(
        db: &Db,
        key: &str,
        slug: &str,
        kind: BlockerKind,
        name: &str,
        target: &str,
    ) -> Result<(i64, bool), Error> {
        blockers::raise(
            db,
            key,
            &NewBlocker {
                slug,
                kind,
                name,
                target: Some(target),
                prose: "needs it",
                detail: None,
                owner: (kind == BlockerKind::Parked).then_some("user"),
                raised_by: "Ada",
                next_ts: Some(T0),
                every_s: Some(300.0),
            },
            T0,
        )
    }

    #[test]
    fn ticket_waits_share_one_cycle_witness_in_every_insertion_order() {
        for first in Edge::ALL {
            for second in Edge::ALL {
                let db = world(&["a", "b", "c"]);
                first.add(&db, KEY, "a", "b").unwrap();
                let back = second.add(&db, KEY, "b", "a").unwrap_err();
                assert!(
                    back.message().contains("a → b → a"),
                    "{first:?} then {second:?}: {back}"
                );
                assert_eq!(
                    crate::daemon::events::drain(&db).unwrap(),
                    [DaemonEvent::BlockerMoved]
                );

                for reverse in [false, true] {
                    let db = world(&["a", "b", "c"]);
                    let mut edges = [(first, "a", "b"), (second, "b", "c")];
                    if reverse {
                        edges.reverse();
                    }
                    for (edge, from, to) in edges {
                        edge.add(&db, KEY, from, to).unwrap();
                    }
                    for third in Edge::ALL {
                        let back = third.add(&db, KEY, "c", "a").unwrap_err();
                        assert!(
                            back.message().contains("a → b → c → a"),
                            "{edges:?} then {third:?}: {back}"
                        );
                    }
                    assert_eq!(open_of(&db, KEY, "c").unwrap(), []);
                    assert_eq!(blockers::open_of(&db, KEY, "c").unwrap(), []);
                    let events = crate::daemon::events::drain(&db).unwrap();
                    assert_eq!(events, vec![DaemonEvent::BlockerMoved; 2]);
                }
            }
        }
    }

    #[test]
    fn ticket_waits_ignore_closed_endpoints_and_other_workspaces() {
        let db = world(&["a", "b", "c", "d"]);
        let other = "/test/other-deps";
        seed(&db, other, &["a", "b"]);
        Edge::Wait.add(&db, KEY, "a", "b").unwrap();
        Edge::Dep.add(&db, KEY, "b", "c").unwrap();
        Edge::Park.add(&db, other, "b", "a").unwrap();
        db.conn()
            .execute(
                "UPDATE subjects SET closed_ts=1 WHERE workspace=?1 AND slug='b'",
                [KEY],
            )
            .unwrap();
        for kind in Edge::ALL {
            let closed = kind.add(&db, KEY, "d", "b").unwrap_err();
            assert!(closed.message().contains("b is closed"), "{closed}");
            assert!(kind.add(&db, KEY, "b", "d").is_err());
            assert!(kind.add(&db, KEY, "d", "missing").is_err());
            assert!(kind.add(&db, KEY, "c", "a").unwrap().1);
        }
    }

    #[test]
    fn ticket_waits_do_not_infer_edges_from_opaque_or_malformed_rows() {
        let db = world(&["a", "b"]);
        for (kind, name, target) in [
            (
                BlockerKind::Wait,
                "probe:custom-condition",
                r#"{"ticket":"b"}"#,
            ),
            (BlockerKind::Wait, "ticket-closed", r#"{"ticket":"b"}"#),
            (
                BlockerKind::Rule,
                "probe:ticket-closed",
                r#"{"ticket":"b"}"#,
            ),
            (
                BlockerKind::Parked,
                "probe:ticket-closed",
                r#"{"ticket":"b","extra":"c"}"#,
            ),
            (
                BlockerKind::Wait,
                "probe:ticket-closed",
                r#"{"ticket":false}"#,
            ),
            (BlockerKind::Wait, "probe:ticket-closed", "b"),
        ] {
            assert!(raise_card(&db, KEY, "a", kind, name, target).unwrap().1);
        }
        assert!(Edge::Dep.add(&db, KEY, "b", "a").unwrap().1);
    }

    #[test]
    fn a_legacy_cycle_is_not_rewritten_on_an_idempotent_raise_and_can_be_cleared() {
        let db = world(&["a", "b"]);
        let (id, _) = Edge::Wait.add(&db, KEY, "a", "b").unwrap();
        db.conn()
            .execute(
                "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
                 VALUES (?1, 'b', 'parked', 'probe:ticket-closed', ?2, 'legacy', 'Ada', ?3)",
                params![KEY, r#"{"ticket":"a"}"#, T0],
            )
            .unwrap();
        let legacy = db.conn().last_insert_rowid();
        crate::daemon::events::drain(&db).unwrap();
        assert_eq!(Edge::Wait.add(&db, KEY, "a", "b").unwrap(), (id, false));
        assert_eq!(crate::daemon::events::drain(&db).unwrap(), []);
        assert_eq!(blockers::open_of(&db, KEY, "b").unwrap()[0].id, legacy);
        assert!(blockers::clear(&db, KEY, legacy, "user", "cleared", T0).unwrap());
        assert!(blockers::clear(&db, KEY, id, "user", "cleared", T0).unwrap());
        let (new_id, fresh) = Edge::Wait.add(&db, KEY, "a", "b").unwrap();
        assert!(fresh);
        assert_ne!(id, new_id);
        assert_eq!(
            blockers::get(&db, KEY, legacy)
                .unwrap()
                .unwrap()
                .outcome
                .as_deref(),
            Some("cleared")
        );
    }

    #[test]
    fn reversed_ticket_wait_writers_cannot_both_commit() {
        use std::sync::Barrier;

        let world = overlord_testkit::World::new();
        let path = overlord_db::path_in(&world.state_dir());
        let open = || Db::open(&path, &world.env).unwrap();
        let db = open();
        seed(&db, KEY, &["a", "b"]);
        let (dep_db, park_db) = (open(), open());
        let start = Barrier::new(2);
        let write = |db: Db, edge: Edge, from, to| {
            start.wait();
            edge.add(&db, KEY, from, to)
        };
        let (dep, park) = std::thread::scope(|scope| {
            let dep = scope.spawn(|| write(dep_db, Edge::Dep, "a", "b"));
            let park = scope.spawn(|| write(park_db, Edge::Park, "b", "a"));
            (dep.join().unwrap(), park.join().unwrap())
        });
        let (loser, cycle) = match (dep, park) {
            (Ok((_, true)), Err(e)) => (e, "a → b → a"),
            (Err(e), Ok((_, true))) => (e, "b → a → b"),
            other => panic!("expected exactly one committed edge: {other:?}"),
        };
        assert!(loser.message().contains(cycle), "{loser}");
        assert_eq!(
            open_all(&db, KEY).unwrap().len() + blockers::open_all(&db, KEY).unwrap().len(),
            1
        );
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
