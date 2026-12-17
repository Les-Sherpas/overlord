//! The Blockers cards (spec 2c, 2d, 3, 4a, 4b, `docs/specs/2026-12-17-agent-idleness.md`) and the probes a
//! `wait-<name>` card runs. A card is open while `cleared_ts` is null. Every write publishes
//! [`DaemonEvent::BlockerMoved`].

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};

use crate::daemon::events::{DaemonEvent, publish};
use crate::idleness::cases::ProbeSpec;

/// What kind of record a card is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockerKind {
    Wait,
    Parked,
    Rule,
    BrokenInfra,
    BrokenAgent,
}

impl BlockerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockerKind::Wait => "wait",
            BlockerKind::Parked => "parked",
            BlockerKind::Rule => "rule",
            BlockerKind::BrokenInfra => "broken-infra",
            BlockerKind::BrokenAgent => "broken-agent",
        }
    }

    pub fn parse(s: &str) -> Option<BlockerKind> {
        [
            BlockerKind::Wait,
            BlockerKind::Parked,
            BlockerKind::Rule,
            BlockerKind::BrokenInfra,
            BlockerKind::BrokenAgent,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// One `blockers` row.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockerRow {
    pub id: i64,
    pub slug: String,
    pub kind: BlockerKind,
    pub name: String,
    pub target: Option<String>,
    pub prose: String,
    pub detail: Option<String>,
    pub owner: Option<String>,
    pub raised_by: String,
    pub raised_ts: f64,
    pub next_ts: Option<f64>,
    pub every_s: Option<f64>,
    pub checks: i64,
    pub broken_runs: i64,
    pub last_ts: Option<f64>,
    pub rung: i64,
    pub nudges: i64,
    pub cleared_ts: Option<f64>,
    pub cleared_by: Option<String>,
    pub outcome: Option<String>,
    pub woken_ts: Option<f64>,
}

/// What [`raise`] records.
#[derive(Debug)]
pub struct NewBlocker<'a> {
    pub slug: &'a str,
    pub kind: BlockerKind,
    pub name: &'a str,
    pub target: Option<&'a str>,
    pub prose: &'a str,
    pub detail: Option<&'a str>,
    pub owner: Option<&'a str>,
    pub raised_by: &'a str,
    pub next_ts: Option<f64>,
    pub every_s: Option<f64>,
}

const COLUMNS: &str = "id, slug, kind, name, target, prose, detail, owner, raised_by, raised_ts, next_ts, every_s, \
                       checks, broken_runs, last_ts, rung, nudges, cleared_ts, cleared_by, outcome, woken_ts";

fn row_of(r: &Row<'_>) -> rusqlite::Result<BlockerRow> {
    let kind: String = r.get(2)?;
    Ok(BlockerRow {
        id: r.get(0)?,
        slug: r.get(1)?,
        kind: BlockerKind::parse(&kind).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                format!("not a blocker kind: {kind}").into(),
            )
        })?,
        name: r.get(3)?,
        target: r.get(4)?,
        prose: r.get(5)?,
        detail: r.get(6)?,
        owner: r.get(7)?,
        raised_by: r.get(8)?,
        raised_ts: r.get(9)?,
        next_ts: r.get(10)?,
        every_s: r.get(11)?,
        checks: r.get(12)?,
        broken_runs: r.get(13)?,
        last_ts: r.get(14)?,
        rung: r.get(15)?,
        nudges: r.get(16)?,
        cleared_ts: r.get(17)?,
        cleared_by: r.get(18)?,
        outcome: r.get(19)?,
        woken_ts: r.get(20)?,
    })
}

/// Raise a card. Idempotent on an open `(slug, kind, name, target)`: the open card's id comes back with `false`.
pub fn raise(db: &Db, key: &str, b: &NewBlocker<'_>, now: f64) -> Result<(i64, bool), Error> {
    let (id, fresh) = db.tx(|conn| -> Result<(i64, bool), Error> {
        let open: Option<i64> = conn
            .query_row(
                "SELECT id FROM blockers WHERE workspace=?1 AND slug=?2 AND kind=?3 AND name=?4 AND target IS ?5
                 AND cleared_ts IS NULL",
                params![key, b.slug, b.kind.as_str(), b.name, b.target],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = open {
            return Ok((id, false));
        }
        conn.execute(
            "INSERT INTO blockers (workspace, slug, kind, name, target, prose, detail, owner, raised_by, raised_ts,
                                   next_ts, every_s)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                key,
                b.slug,
                b.kind.as_str(),
                b.name,
                b.target,
                b.prose,
                b.detail,
                b.owner,
                b.raised_by,
                now,
                b.next_ts,
                b.every_s
            ],
        )?;
        Ok((conn.last_insert_rowid(), true))
    })?;
    if fresh {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok((id, fresh))
}

/// End an open card: who ended it and how. False when it was not open.
pub fn clear(
    db: &Db,
    key: &str,
    id: i64,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<bool, Error> {
    let n = db.tx(|conn| {
        conn.execute(
            "UPDATE blockers SET cleared_ts=?3, cleared_by=?4, outcome=?5
             WHERE workspace=?1 AND id=?2 AND cleared_ts IS NULL",
            params![key, id, now, by, outcome],
        )
    })?;
    if n > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(n > 0)
}

/// One card, open or ended.
pub fn get(db: &Db, key: &str, id: i64) -> Result<Option<BlockerRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM blockers WHERE workspace=? AND id=?"),
            params![key, id],
            row_of,
        )
        .optional()?)
}

fn open(db: &Db, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<BlockerRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM blockers WHERE workspace=?1 AND cleared_ts IS NULL {filter} ORDER BY raised_ts, id"
    ))?;
    Ok(stmt
        .query_map(args, row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The open cards of one task, oldest first.
pub fn open_of(db: &Db, key: &str, slug: &str) -> Result<Vec<BlockerRow>, Error> {
    open(db, "AND slug=?2", &[&key, &slug])
}

/// Every open card of the workspace, oldest first.
pub fn open_all(db: &Db, key: &str) -> Result<Vec<BlockerRow>, Error> {
    open(db, "", &[&key])
}

/// Run one UPDATE; publish only when it changed a row.
fn update(db: &Db, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<(), Error> {
    if db.tx(|conn| conn.execute(sql, args))? > 0 {
        publish(db, DaemonEvent::BlockerMoved);
    }
    Ok(())
}

/// A probe ran: when it runs next, its totals and its last output.
#[allow(clippy::too_many_arguments)]
pub fn record_probe_run(
    db: &Db,
    key: &str,
    id: i64,
    next_ts: f64,
    checks: i64,
    broken_runs: i64,
    detail: Option<&str>,
    now: f64,
) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET next_ts=?3, checks=?4, broken_runs=?5, detail=?6, last_ts=?7
         WHERE workspace=?1 AND id=?2",
        &[&key, &id, &next_ts, &checks, &broken_runs, &detail, &now],
    )
}

/// When to look at the card again; none stops the looking.
pub fn set_next(db: &Db, key: &str, id: i64, next_ts: Option<f64>) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET next_ts=?3 WHERE workspace=?1 AND id=?2",
        &[&key, &id, &next_ts],
    )
}

/// The broken-agent ladder step the card reached.
pub fn set_rung(db: &Db, key: &str, id: i64, rung: i64) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET rung=?3 WHERE workspace=?1 AND id=?2",
        &[&key, &id, &rung],
    )
}

/// Nudges a review rule sent to the reviewer.
pub fn set_nudges(db: &Db, key: &str, id: i64, nudges: i64) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET nudges=?3 WHERE workspace=?1 AND id=?2",
        &[&key, &id, &nudges],
    )
}

/// The holder was told the card ended. A no-op on an open card.
pub fn mark_woken(db: &Db, key: &str, id: i64, now: f64) -> Result<(), Error> {
    update(
        db,
        "UPDATE blockers SET woken_ts=?3 WHERE workspace=?1 AND id=?2 AND cleared_ts IS NOT NULL",
        &[&key, &id, &now],
    )
}

/// A stored probe.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeRow {
    pub name: String,
    pub description: String,
    pub script: String,
    pub created_by: String,
}

/// Store a probe. The same name with the same script is a no-op; the same name with another script is refused, naming
/// what the stored one is for.
pub fn put_probe(db: &Db, key: &str, spec: &ProbeSpec, by: &str, now: f64) -> Result<(), Error> {
    // Read and insert in one write transaction: two agents storing the same name cannot both see none.
    db.tx(|conn| -> Result<(), Error> {
        if let Some(stored) = probe(db, key, &spec.name)? {
            if stored.script == spec.script {
                return Ok(());
            }
            return Err(Error::refused(format!(
                "a probe named {} exists (\"{}\") with another script: wait on it by that name without --script, or pick a different name",
                spec.name, stored.description
            )));
        }
        conn.execute(
            "INSERT INTO probes (workspace, name, description, script, created_by, created_ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key, spec.name, spec.description, spec.script, by, now],
        )?;
        Ok(())
    })
}

/// The probe named `name`.
pub fn probe(db: &Db, key: &str, name: &str) -> Result<Option<ProbeRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT name, description, script, created_by FROM probes WHERE workspace=? AND name=?",
            params![key, name],
            |r| {
                Ok(ProbeRow {
                    name: r.get(0)?,
                    description: r.get(1)?,
                    script: r.get(2)?,
                    created_by: r.get(3)?,
                })
            },
        )
        .optional()?)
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
    use crate::idleness::cases::{Interpreter, ProbeSpec};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;

    const KEY: &str = "/test/blockers";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, created_ts) VALUES (?, 'a', ?)",
                params![KEY, T0],
            )
            .unwrap();
        db
    }

    fn card<'a>(name: &'a str, target: Option<&'a str>) -> NewBlocker<'a> {
        NewBlocker {
            slug: "a",
            kind: BlockerKind::Wait,
            name,
            target,
            prose: "Waits.",
            detail: None,
            owner: None,
            raised_by: "Ada",
            next_ts: None,
            every_s: None,
        }
    }

    fn spec(script: &str) -> ProbeSpec {
        ProbeSpec {
            name: "skill-published".to_owned(),
            description: "The skill is out.".to_owned(),
            script: script.to_owned(),
            interpreter: Interpreter::Sh,
            first_ts: T0,
            every_s: 300.0,
        }
    }

    #[test]
    fn raising_an_open_card_twice_returns_its_one_id_and_a_other_target_is_another_card() {
        let db = world();
        let (id, fresh) = raise(&db, KEY, &card("pr-checks-done", None), T0).unwrap();
        assert!(fresh);
        assert_eq!(
            raise(&db, KEY, &card("pr-checks-done", None), T0 + 1.0).unwrap(),
            (id, false)
        );
        let (other, fresh) = raise(
            &db,
            KEY,
            &card("pr-checks-done", Some("https://github.com/o/r/pull/1")),
            T0,
        )
        .unwrap();
        assert!(fresh && other != id);
        assert_eq!(open_of(&db, KEY, "a").unwrap().len(), 2);
    }

    #[test]
    fn clearing_records_who_and_how_drops_the_card_from_the_open_ones_and_frees_the_key() {
        let db = world();
        let (id, _) = raise(&db, KEY, &card("pr-checks-done", None), T0).unwrap();
        assert!(clear(&db, KEY, id, "overlord", "passed", T0 + 9.0).unwrap());
        assert!(!clear(&db, KEY, id, "user", "cleared", T0 + 10.0).unwrap());
        let row = get(&db, KEY, id).unwrap().unwrap();
        assert_eq!(
            (
                row.cleared_by.as_deref(),
                row.outcome.as_deref(),
                row.cleared_ts
            ),
            (Some("overlord"), Some("passed"), Some(T0 + 9.0))
        );
        assert_eq!(open_all(&db, KEY).unwrap().len(), 0);
        let (again, fresh) = raise(&db, KEY, &card("pr-checks-done", None), T0 + 20.0).unwrap();
        assert!(fresh && again != id);
    }

    #[test]
    fn a_probe_run_the_rung_the_nudges_and_the_wake_are_kept_on_the_card() {
        let db = world();
        let (id, _) = raise(&db, KEY, &card("probe:skill-published", None), T0).unwrap();
        record_probe_run(&db, KEY, id, T0 + 300.0, 3, 1, Some("not yet"), T0 + 5.0).unwrap();
        set_rung(&db, KEY, id, 2).unwrap();
        set_nudges(&db, KEY, id, 1).unwrap();
        set_next(&db, KEY, id, None).unwrap();
        mark_woken(&db, KEY, id, T0 + 6.0).unwrap();
        assert_eq!(
            get(&db, KEY, id).unwrap().unwrap().woken_ts,
            None,
            "an open card is never woken"
        );
        clear(&db, KEY, id, "overlord", "passed", T0 + 6.0).unwrap();
        mark_woken(&db, KEY, id, T0 + 6.0).unwrap();
        let row = get(&db, KEY, id).unwrap().unwrap();
        assert_eq!(
            (row.checks, row.broken_runs, row.rung, row.nudges),
            (3, 1, 2, 1)
        );
        assert_eq!(
            (row.detail.as_deref(), row.last_ts, row.next_ts),
            (Some("not yet"), Some(T0 + 5.0), None)
        );
        assert_eq!(row.woken_ts, Some(T0 + 6.0));
    }

    #[test]
    fn a_probe_name_takes_its_own_script_again_and_refuses_another() {
        let db = world();
        put_probe(&db, KEY, &spec("#!/bin/sh\nexit 1"), "Ada", T0).unwrap();
        put_probe(&db, KEY, &spec("#!/bin/sh\nexit 1"), "Bo", T0 + 1.0).unwrap();
        let refused = put_probe(&db, KEY, &spec("#!/bin/sh\nexit 0"), "Bo", T0 + 2.0).unwrap_err();
        assert!(
            refused.message().contains("The skill is out."),
            "{}",
            refused.message()
        );
        assert_eq!(
            probe(&db, KEY, "skill-published")
                .unwrap()
                .unwrap()
                .created_by,
            "Ada"
        );
        assert!(probe(&db, KEY, "nope").unwrap().is_none());
    }
}
