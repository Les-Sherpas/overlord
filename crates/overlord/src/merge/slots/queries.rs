//! The questions other modules ask of `merge_slot`: whole queries as functions, and the subqueries other tables' queries
//! splice in as SQL fragments. Each fragment names the aliases it expects (`s` a `subjects` row, `p` a `task_links`
//! row) and the aliases it binds (`q`, `o`, `m`, `d` a `merge_slot` row, `e` a `merge_event` row), so the slot's columns
//! and join shape live here alone.

use super::rows::{SlotState, merged_kinds_sql};
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::params;

/// A merge slot `q` (a `merge_slot` row under that alias) settled its pull request: merged, or cancelled once it was
/// closed on GitHub (`closed-outside`; a slot its session cancelled says nothing of its pull request). A macro so
/// constants can splice it with `concat!`.
macro_rules! settled_slot_sql {
    () => {
        "(q.state='merged' OR (q.state='cancelled' AND EXISTS (
           SELECT 1 FROM merge_event e WHERE e.workspace=q.workspace AND e.slot_no=q.slot_no
              AND e.kind='closed-outside')))"
    };
}
pub(crate) use settled_slot_sql;

/// A merge slot holding the pull request of link `p` (a `task_links` row under that alias) settled it
/// ([`settled_slot_sql!`]).
macro_rules! link_settled_by_slot_sql {
    () => {
        concat!(
            "EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace AND q.repo=p.repo
                         AND q.pr=p.pr AND ",
            $crate::merge::slots::settled_slot_sql!(),
            ")"
        )
    };
}
pub(crate) use link_settled_by_slot_sql;

/// A merge slot holding the pull request of link `p` merged it.
macro_rules! link_merged_by_slot_sql {
    () => {
        "EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace AND q.repo=p.repo AND q.pr=p.pr AND q.state='merged')"
    };
}
pub(crate) use link_merged_by_slot_sql;

/// The base of link `p`'s merge slot (`p.slot_no`), NULL without one.
macro_rules! link_base_of_slot_sql {
    () => {
        "(SELECT q.base FROM merge_slot q WHERE q.workspace=p.workspace
                                       AND q.slot_no=p.slot_no)"
    };
}
pub(crate) use link_base_of_slot_sql;

/// A slot of ticket `s` logged an event of a kind in `$kinds` (an SQL list literal, e.g. [`merged_kinds_sql!`]).
macro_rules! ticket_slot_event_sql {
    ($($kinds:tt)+) => {
        concat!(
            "EXISTS (SELECT 1 FROM merge_slot q JOIN merge_event e
                               ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                              WHERE q.workspace=s.workspace AND q.slug=s.slug
                                AND e.kind IN ",
            $($kinds)+,
            ")"
        )
    };
}
pub(crate) use ticket_slot_event_sql;

/// A slot of ticket `s` holds a clean owner review of its attached head, using the newest owner verdict.
macro_rules! ticket_slot_self_reviewed_sql {
    () => {
        "EXISTS (SELECT 1 FROM merge_slot q JOIN merge_self_reviews r
                               ON r.workspace=q.workspace AND r.repo=q.repo
                              AND r.pr=q.pr AND r.sha=q.head_sha
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND r.findings=0 AND r.session <> 'overlord'
                                AND NOT EXISTS (SELECT 1 FROM merge_self_reviews n
                                                 WHERE n.workspace=r.workspace AND n.repo=r.repo AND n.pr=r.pr
                                                   AND n.sha=r.sha AND n.session <> 'overlord'
                                                   AND (n.ts>r.ts OR (n.ts=r.ts AND n.id>r.id))))"
    };
}
pub(crate) use ticket_slot_self_reviewed_sql;

/// A slot of ticket `s` has a pull request attached.
macro_rules! ticket_slot_pr_sql {
    () => {
        "EXISTS (SELECT 1 FROM merge_slot q
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND q.pr IS NOT NULL)"
    };
}
pub(crate) use ticket_slot_pr_sql;

/// When the ticket `s` (a `subjects` row under that alias) last merged a pull request: the newest `merged`,
/// `merged-outside` or `merged-in-train` event of any of its `merged` merge slots; NULL while none merged. What the
/// supervisor's idle nudge (`supervisor::tickets`) and a closing ticket's final state read.
pub const MERGED_TS_SQL: &str = concat!(
    "(SELECT MAX(e.ts) FROM merge_slot q JOIN merge_event e
     ON e.workspace=q.workspace AND e.slot_no=q.slot_no AND e.kind IN ",
    merged_kinds_sql!(),
    "
   WHERE q.workspace=s.workspace AND q.slug=s.slug AND q.state='merged')"
);

/// The size of ticket `s`'s first ordered slot, NULL without one.
pub const TICKET_FIRST_SLOT_SIZE_SQL: &str = "(SELECT q.size FROM merge_slot q
                           WHERE q.workspace=s.workspace AND q.slug=s.slug
                           ORDER BY q.ordered_ts LIMIT 1)";

/// The newest pull request ticket `s` links (`task_links`) is one a merge slot of the ticket (`d`) merged.
pub const NEWEST_LINK_MERGED_BY_SLOT_SQL: &str = "EXISTS (SELECT 1 FROM task_links p JOIN merge_slot d ON d.workspace=p.workspace AND d.slug=p.slug
                          AND d.pr=p.pr AND d.repo=p.repo AND d.state='merged'
                        WHERE p.link_id=(SELECT MAX(l.link_id) FROM task_links l WHERE l.workspace=s.workspace
                          AND l.slug=s.slug AND l.pr IS NOT NULL))";

/// Ticket `s` holds a live slot (`o`, [`SlotState::LIVE_SQL`]).
pub fn ticket_live_slot_sql() -> String {
    format!(
        "EXISTS (SELECT 1 FROM merge_slot o WHERE o.workspace=s.workspace AND o.slug=s.slug
             AND o.state IN {})",
        SlotState::LIVE_SQL
    )
}

/// Ticket `s` holds a slot (`m`) that is ready or called.
pub fn ticket_called_or_ready_slot_sql() -> String {
    format!(
        "EXISTS (SELECT 1 FROM merge_slot m WHERE m.workspace=s.workspace AND m.slug=s.slug
                   AND m.state IN {})",
        SlotState::sql_list(&[SlotState::Ready, SlotState::Called])
    )
}

/// One row per ticket of workspace `?1` holding a ready or called slot: its newest such slot (`m`) as `slug`,
/// `updated_ts`, `head_sha`, `state`, `note`, `slot_no`, and `progress_ts`, the slot's newest merge event (a
/// self-review, a call, a new head) or its order. With one MAX, SQLite takes the bare columns from the row holding it: a
/// slug's newest slot. A `SELECT` for a CTE.
pub fn ready_slot_progress_sql() -> String {
    format!(
        "SELECT m.slug, MAX(m.updated_ts) AS updated_ts, m.head_sha, m.state, m.note, m.slot_no,
                  MAX(m.ordered_ts, COALESCE((SELECT MAX(e.ts) FROM merge_event e
                    WHERE e.workspace=m.workspace AND e.slot_no=m.slot_no), 0)) AS progress_ts
             FROM merge_slot m
            WHERE m.workspace=?1 AND m.state IN {}
            GROUP BY m.slug",
        SlotState::sql_list(&[SlotState::Ready, SlotState::Called])
    )
}

/// Event kinds as an SQL list for `kind IN {..}`, in the order given.
pub fn kinds_sql(kinds: &[&str]) -> String {
    format!(
        "({})",
        kinds
            .iter()
            .map(|k| format!("'{k}'"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// The pull requests `slug`'s merge slots hold, as `(repo lowercased, number)`.
pub fn prs_of_ticket(db: &Db, key: &str, slug: &str) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, pr FROM merge_slot WHERE workspace=?1 AND slug=?2 AND pr IS NOT NULL ORDER BY repo, pr",
    )?;
    let rows = stmt
        .query_map(params![key, slug], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Whether `repo#number` settled merged or closed by what overlordd already knows: its merge slot, or a ticket's pull
/// request read from GitHub (`task_links`).
pub fn pr_settled(db: &Db, key: &str, repo: &str, number: i64) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            concat!(
                "SELECT 1 WHERE EXISTS (
               SELECT 1 FROM merge_slot q WHERE q.workspace=?1 AND q.repo=lower(?2) AND q.pr=?3
                 AND ",
                settled_slot_sql!(),
                ")
             OR EXISTS (
               SELECT 1 FROM task_links p WHERE p.workspace=?1 AND p.repo=lower(?2) AND p.pr=?3
                 AND p.state IN ('merged','closed'))"
            ),
            params![key, repo, number],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// When any slot of ticket `slug` last moved (`updated_ts`), `None` without one.
pub fn ticket_slot_moved_ts(db: &Db, key: &str, slug: &str) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(updated_ts) FROM merge_slot WHERE workspace=? AND slug=?",
            [key, slug],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// Slot `slot_no`'s ticket, repository and pull request, if the slot exists.
pub fn slot_ticket_pr(
    db: &Db,
    key: &str,
    slot_no: i64,
) -> Result<Option<(String, String, Option<i64>)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT slug, repo, pr FROM merge_slot WHERE workspace=?1 AND slot_no=?2",
            params![key, slot_no],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// Ticket `slug`'s `merged` slot whose merge event ([`merged_kinds_sql!`]) is the newest, as `(slot_no, pr)`.
pub fn newest_merged_slot(db: &Db, key: &str, slug: &str) -> Result<Option<(i64, i64)>, Error> {
    Ok(db
        .conn()
        .query_row(
            concat!(
                "SELECT q.slot_no, q.pr FROM merge_slot q JOIN merge_event e
               ON e.workspace=q.workspace AND e.slot_no=q.slot_no
              AND e.kind IN ",
                merged_kinds_sql!(),
                "
             WHERE q.workspace=?1 AND q.slug=?2 AND q.state=?3 AND q.pr IS NOT NULL
             ORDER BY e.ts DESC, e.id DESC LIMIT 1"
            ),
            [key, slug, SlotState::Merged.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// The first instant of an event of a kind in `kinds` ([`super::event_kind`]) across every slot of ticket `slug`, or
/// `None`.
pub fn ticket_first_event_ts(
    db: &Db,
    key: &str,
    slug: &str,
    kinds: &[&str],
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT MIN(e.ts) FROM merge_slot q JOIN merge_event e
                   ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                  WHERE q.workspace=?1 AND q.slug=?2 AND e.kind IN {}",
                kinds_sql(kinds)
            ),
            [key, slug],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// The most lines any head of ticket `slug`'s slots' pull requests changed (`merge_head_facts`).
pub fn ticket_max_changed_lines(db: &Db, key: &str, slug: &str) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(h.changed_lines) FROM merge_slot q JOIN merge_head_facts h
               ON h.workspace=q.workspace AND h.repo=q.repo AND h.pr=q.pr
              WHERE q.workspace=?1 AND q.slug=?2",
            [key, slug],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// The workspace's preparing, ready and expired slots (attached, not called) as `(slug, head_sha, slot_no)`, by slot
/// number.
pub fn attached_uncalled_slots(db: &Db, key: &str) -> Result<Vec<(String, String, i64)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT slug, head_sha, slot_no FROM merge_slot
          WHERE workspace=?1 AND state IN {}
          ORDER BY slot_no",
        SlotState::sql_list(&[SlotState::Preparing, SlotState::Ready, SlotState::Expired])
    ))?;
    let rows = stmt
        .query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::super::rows::{SETTLED_KINDS_SQL, event_kind};
    use super::{kinds_sql, merged_kinds_sql};

    #[test]
    fn the_kind_lists_spliced_into_sql_are_the_named_kinds() {
        assert_eq!(merged_kinds_sql!(), kinds_sql(&event_kind::MERGED_KINDS));
        let mut settled = event_kind::MERGED_KINDS.to_vec();
        settled.push(event_kind::CLOSED_OUTSIDE);
        assert_eq!(SETTLED_KINDS_SQL, kinds_sql(&settled));
        assert_eq!(
            merged_kinds_sql!(),
            "('merged','merged-outside','merged-in-train')"
        );
        assert_eq!(
            SETTLED_KINDS_SQL,
            "('merged','merged-outside','merged-in-train','closed-outside')"
        );
        assert!(settled_slot_sql!().contains(&format!("e.kind='{}'", event_kind::CLOSED_OUTSIDE)));
    }
}
