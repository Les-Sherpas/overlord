//! The `upgrades` rows, one per release install overlord drove (`target` and `installed` are versions). An automatic one is `armed`
//! first (overlordd's countdown, `fire_ts`), then `requested` when it is handed to the Mac; one by hand (`overlord
//! upgrade --ref`) is `requested` at once. A row stays open until it is settled: `landed`, `failed: <why>` or
//! `cancelled by <who>`. At most one row is open at a time: every write reads the open row in the same transaction.
//!
//! Every write appends upgrade facts (`overlord_db::state`); the projector folds them and writes the row in the same
//! transaction. A row lands when some process records the installed pin ([`record_installed`]), not because a given
//! pass ran.

use overlord_core::state::hhmm;
use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_db::state::{
    Entity, NewFact, UpgradeBody, append, command_key, installed_key, shadow_of,
};
use rusqlite::{OptionalExtension as _, ToSql};

/// One `upgrades` row, as the store and the advisor read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Upgrade {
    pub id: i64,
    pub target: String,
    pub by: String,
    pub armed_ts: Option<f64>,
    pub fire_ts: Option<f64>,
    pub requested_ts: Option<f64>,
    pub outcome: Option<String>,
    pub outcome_ts: Option<f64>,
    pub told: Option<String>,
    /// The pin installed when the row was armed or requested; `None` on a row older than migration 82.
    pub installed: Option<String>,
}

/// Who an automatic row is by: overlordd's countdown armed and fired it; any other `by` is a person's request.
pub const COUNTDOWN_BY: &str = "overlordd";

impl Upgrade {
    /// Whether a person requested this row (`overlord upgrade --ref`, the web's Upgrade now), even one that fired a
    /// countdown early, rather than overlordd's countdown.
    pub fn by_hand(&self) -> bool {
        self.by != COUNTDOWN_BY
    }
}

/// How long overlordd announces an automatic upgrade before it fires (`upgrade.countdown-seconds`,
/// `overlordd.json`): the pin shows the countdown, and the user may cancel it.
pub(crate) fn countdown(env: &Env) -> f64 {
    let default = crate::config::daemon::UPGRADE_COUNTDOWN_DEFAULT;
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds, far below f64's exact range"
    )]
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::UPGRADE_COUNTDOWN,
        default,
    )
    .unwrap_or(default) as f64;
    seconds
}

const SELECT: &str = "SELECT id, target, by, armed_ts, fire_ts, requested_ts, outcome, outcome_ts, told, installed \
                      FROM upgrades";

fn upgrade_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<Upgrade> {
    Ok(Upgrade {
        id: r.get(0)?,
        target: r.get(1)?,
        by: r.get(2)?,
        armed_ts: r.get(3)?,
        fire_ts: r.get(4)?,
        requested_ts: r.get(5)?,
        outcome: r.get(6)?,
        outcome_ts: r.get(7)?,
        told: r.get(8)?,
        installed: r.get(9)?,
    })
}

fn one(db: &Db, tail: &str, params: &[&dyn ToSql]) -> Result<Option<Upgrade>, Error> {
    Ok(db
        .conn()
        .query_row(&format!("{SELECT} {tail}"), params, upgrade_of)
        .optional()?)
}

pub fn open_upgrade(db: &Db) -> Result<Option<Upgrade>, Error> {
    one(db, "WHERE outcome IS NULL ORDER BY id DESC LIMIT 1", &[])
}

/// The newest row for `target`, settled or not.
pub fn last_for(db: &Db, target: &str) -> Result<Option<Upgrade>, Error> {
    one(db, "WHERE target=? ORDER BY id DESC LIMIT 1", &[&target])
}

/// The newest row, settled or not: what the pin describes once nothing is open.
pub fn latest(db: &Db) -> Result<Option<Upgrade>, Error> {
    one(db, "ORDER BY id DESC LIMIT 1", &[])
}

fn row_by_id(db: &Db, id: i64) -> Result<Upgrade, Error> {
    one(db, "WHERE id=?", &[&id])?
        .ok_or_else(|| Error::internal(format!("upgrade {id} disappeared")))
}

/// One upgrade fact as overlord-wide (`workspace=''`, `subject=''`).
fn upgrade_fact(body: &UpgradeBody, key: String, now: f64, by: &str) -> NewFact {
    NewFact {
        workspace: String::new(),
        subject: String::new(),
        key,
        source_ts: None,
        observed_ts: now,
        by: by.to_owned(),
        kind: body.kind(),
        body: body.to_value(),
    }
}

/// Append one command about row `id`, keyed by the row and the entity's `last_seq` read in this same transaction, so
/// each command is one event and two callers can never share a key. A command the log already holds is refused
/// loudly, never taken as done.
fn command(db: &Db, id: i64, body: &UpgradeBody, now: f64, by: &str) -> Result<(), Error> {
    if !db.in_transaction() {
        return Err(Error::internal(
            "an upgrade command is appended inside the transaction that checked it",
        ));
    }
    let after = shadow_of(db, &Entity::Upgrade { id })?.map_or(0, |s| s.last_seq);
    if append(db, &[upgrade_fact(body, command_key(id, after), now, by)])?.is_empty() {
        return Err(Error::internal(format!(
            "upgrade {id}: {} after fact {after} is already on record",
            body.kind().as_str()
        )));
    }
    Ok(())
}

/// The id the next row takes: rows are never deleted, so the highest plus one is never reused.
fn next_id(db: &Db) -> Result<i64, Error> {
    Ok(db
        .conn()
        .query_row("SELECT coalesce(max(id), 0) + 1 FROM upgrades", [], |r| {
            r.get(0)
        })?)
}

/// overlordd's countdown: an `armed` row firing `upgrade.countdown-seconds` from now, with the pin installed now.
/// Refused while another row is open.
pub fn arm(
    db: &Db,
    env: &Env,
    target: &str,
    now: f64,
    installed: Option<&str>,
) -> Result<Upgrade, Error> {
    let id = db.tx(|_| -> Result<i64, Error> {
        if let Some(open) = open_upgrade(db)? {
            return Err(Error::refused(format!(
                "upgrade {} to {} is still open",
                open.id, open.target
            )));
        }
        let next = next_id(db)?;
        command(
            db,
            next,
            &UpgradeBody::Armed {
                id: next,
                target: target.to_owned(),
                fire_ts: now + countdown(env),
                installed: installed.map(str::to_owned),
            },
            now,
            COUNTDOWN_BY,
        )?;
        Ok(next)
    })?;
    row_by_id(db, id)
}

/// The row is armed and open: the only state a retarget or a fire applies to.
fn armed_open(row: Option<&Upgrade>, id: i64) -> bool {
    row.is_some_and(|r| r.id == id && r.outcome.is_none() && r.requested_ts.is_none())
}

/// An armed row follows the newest release while it counts down; its fire time stays the one announced. False, with no
/// fact appended, when the row is no longer armed and open.
pub fn retarget(db: &Db, id: i64, target: &str, now: f64) -> Result<bool, Error> {
    db.tx(|_| -> Result<bool, Error> {
        if !armed_open(open_upgrade(db)?.as_ref(), id) {
            return Ok(false);
        }
        command(
            db,
            id,
            &UpgradeBody::Retargeted {
                id,
                target: target.to_owned(),
            },
            now,
            COUNTDOWN_BY,
        )?;
        Ok(true)
    })
}

/// overlordd's countdown ended: the armed row is handed to the Mac now, from the pin installed now. Refused when the
/// row is no longer armed and open.
pub fn mark_requested(
    db: &Db,
    id: i64,
    now: f64,
    installed: Option<&str>,
) -> Result<Upgrade, Error> {
    db.tx(|_| -> Result<(), Error> {
        let open = open_upgrade(db)?;
        let Some(open) = open.filter(|o| armed_open(Some(o), id)) else {
            return Err(Error::refused(format!(
                "upgrade {id} is not armed: nothing to fire"
            )));
        };
        command(
            db,
            id,
            &UpgradeBody::Requested {
                id,
                target: open.target,
                by: open.by,
                installed: installed.map(str::to_owned),
            },
            now,
            COUNTDOWN_BY,
        )
    })?;
    row_by_id(db, id)
}

/// `overlord upgrade --ref`: an armed row fires now with this target, else a new row is requested; the pin installed
/// now is recorded with it. A person's decision, so it never waits on the countdown or a merge; refused while
/// one is already running.
pub fn request_now(
    db: &Db,
    target: &str,
    by: &str,
    now: f64,
    installed: Option<&str>,
) -> Result<Upgrade, Error> {
    let id = db.tx(|_| -> Result<i64, Error> {
        let open = open_upgrade(db)?;
        if let Some(requested) = open.as_ref().and_then(|o| o.requested_ts) {
            let target = open.as_ref().map_or("", |o| o.target.as_str());
            return Err(Error::refused(format!(
                "the upgrade to {} is already running since {}",
                target,
                hhmm(requested)
            )));
        }
        let row = match open {
            Some(o) => o.id,
            None => next_id(db)?,
        };
        command(
            db,
            row,
            &UpgradeBody::Requested {
                id: row,
                target: target.to_owned(),
                by: by.to_owned(),
                installed: installed.map(str::to_owned),
            },
            now,
            by,
        )?;
        Ok(row)
    })?;
    row_by_id(db, id)
}

/// `overlord upgrade --cancel`, or overlordd once `upgrade.auto` is off: the countdown stops. Nothing armed, or a
/// build already on the Mac, is refused.
pub fn cancel(db: &Db, by: &str, now: f64) -> Result<Upgrade, Error> {
    let id = db.tx(|_| -> Result<i64, Error> {
        let Some(open) = open_upgrade(db)? else {
            return Err(Error::refused("no upgrade is armed: nothing to cancel"));
        };
        if let Some(requested) = open.requested_ts {
            return Err(Error::refused(format!(
                "the upgrade to {} was handed to the upgrade job at {}: overlord cannot stop it",
                open.target,
                hhmm(requested)
            )));
        }
        command(
            db,
            open.id,
            &UpgradeBody::Cancelled {
                id: open.id,
                by: by.to_owned(),
            },
            now,
            by,
        )?;
        Ok(open.id)
    })?;
    row_by_id(db, id)
}

/// The row failed: `failed: <why>`. False, with no fact appended, when it is already settled (its outcome stays).
pub fn fail(db: &Db, id: i64, why: &str, now: f64, by: &str) -> Result<bool, Error> {
    db.tx(|_| -> Result<bool, Error> {
        if row_by_id(db, id)?.outcome.is_some() {
            return Ok(false);
        }
        command(
            db,
            id,
            &UpgradeBody::Failed {
                id,
                why: why.to_owned(),
            },
            now,
            by,
        )?;
        Ok(true)
    })
}

/// Record the installed version for the open row: an `image.installed` fact carrying whether it holds the row's
/// target (`contains`: the same version or a newer one, asked here and never by the fold). The fold lands the row once the pin is
/// its install, whoever built it: the pin equal to the target, or a pin that changed since the row recorded one and
/// descends from the target. Every process that reads the pin calls it, and `settle_open` records the target itself
/// once the upgrade job reports it installed (exit 0). A pin already recorded for this row and target asks nothing
/// again. Returns the row when it is landed.
pub fn record_installed(
    db: &Db,
    installed: Option<&str>,
    contains: &dyn Fn(&str) -> bool,
    now: f64,
    by: &str,
) -> Result<Option<Upgrade>, Error> {
    let (Some(open), Some(installed)) = (open_upgrade(db)?, installed) else {
        return Ok(None);
    };
    let key = installed_key(open.id, installed, &open.target);
    let recorded: Option<String> = db
        .conn()
        .query_row(
            "SELECT key FROM facts WHERE workspace='' AND subject='' AND kind='image.installed' AND key=?",
            [&key],
            |r| r.get(0),
        )
        .optional()?;
    if recorded.is_none() {
        let descends = contains(&open.target);
        db.tx(|_| -> Result<(), Error> {
            let still = open_upgrade(db)?;
            // The row moved while `contains` answered: the answer is for a target it no longer has, so it is not recorded.
            if still.is_none_or(|s| s.id != open.id || s.target != open.target) {
                return Ok(());
            }
            append(
                db,
                &[upgrade_fact(
                    &UpgradeBody::Installed {
                        id: open.id,
                        pin: installed.to_owned(),
                        target: open.target.clone(),
                        descends,
                    },
                    key,
                    now,
                    by,
                )],
            )?;
            Ok(())
        })?;
    }
    let row = row_by_id(db, open.id)?;
    Ok((row.outcome.as_deref() == Some("landed")).then_some(row))
}

/// The main session was mailed about this row's `what` (`armed`, `failed`).
pub fn mark_told(db: &Db, id: i64, what: &str, now: f64) -> Result<(), Error> {
    db.tx(|_| {
        command(
            db,
            id,
            &UpgradeBody::Told {
                id,
                what: what.to_owned(),
            },
            now,
            "overlordd",
        )
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::*;

    const T0: f64 = 1_800_000_000.0;
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn world() -> Db {
        let db = testdb();
        db.conn()
            .execute_batch(&format!(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/test/r', {T0}, {T0});
                 INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES ('/test/r', 'Q', 'lead', 1, {T0});"
            ))
            .unwrap();
        db
    }

    #[test]
    fn arms_a_countdown_retargets_it_fires_it_lands_it_on_the_pins_read() {
        let db = world();
        let armed = arm(&db, &Env::empty(), A, T0, None).unwrap();
        assert_eq!(armed.fire_ts, Some(T0 + countdown(&Env::empty())));
        assert_eq!(armed.requested_ts, None);
        assert!(retarget(&db, armed.id, B, T0 + 1.0).unwrap());
        assert_eq!(open_upgrade(&db).unwrap().unwrap().target, B);
        let fired = mark_requested(&db, armed.id, T0 + countdown(&Env::empty()), None).unwrap();
        assert_eq!(fired.requested_ts, Some(T0 + countdown(&Env::empty())));
        assert!(!retarget(&db, armed.id, A, T0 + countdown(&Env::empty()) + 1.0).unwrap());
        let landed = record_installed(&db, Some(B), &|_| true, T0 + 1200.0, "test").unwrap();
        assert_eq!(landed.unwrap().outcome_ts, Some(T0 + 1200.0));
        assert_eq!(open_upgrade(&db).unwrap(), None);
        assert_eq!(
            latest(&db).unwrap().unwrap().outcome.as_deref(),
            Some("landed")
        );
        assert_eq!(
            last_for(&db, B).unwrap().unwrap().outcome.as_deref(),
            Some("landed")
        );
    }

    #[test]
    fn keeps_one_row_open() {
        let db = world();
        arm(&db, &Env::empty(), A, T0, None).unwrap();
        assert!(
            arm(&db, &Env::empty(), B, T0, None)
                .unwrap_err()
                .is_refusal()
        );
        let now = request_now(&db, B, "user", T0, None).unwrap();
        assert_eq!(now.target, B);
        assert_eq!(now.requested_ts, Some(T0));
        let err = request_now(&db, A, "user", T0 + 1.0, None).unwrap_err();
        assert!(err.message().contains("already running since"), "{err}");
    }

    #[test]
    fn ref_turns_an_armed_row_into_a_request_with_the_given_target() {
        let db = world();
        let armed = arm(&db, &Env::empty(), A, T0, None).unwrap();
        let now = request_now(&db, B, "Q", T0 + 5.0, None).unwrap();
        assert_eq!(now.id, armed.id);
        assert_eq!(now.target, B);
        assert_eq!(now.by, "Q");
    }

    #[test]
    fn cancels_an_armed_row_only() {
        let db = world();
        let err = cancel(&db, "Q", T0).unwrap_err();
        assert!(err.message().contains("nothing to cancel"));
        arm(&db, &Env::empty(), A, T0, None).unwrap();
        assert_eq!(
            cancel(&db, "Q", T0 + 1.0).unwrap().outcome.as_deref(),
            Some("cancelled by Q")
        );
        assert_eq!(open_upgrade(&db).unwrap(), None);
        let id = arm(&db, &Env::empty(), B, T0, None).unwrap().id;
        mark_requested(&db, id, T0, None).unwrap();
        let err = cancel(&db, "Q", T0).unwrap_err();
        assert!(err.message().contains("handed to the upgrade job"), "{err}");
    }

    #[test]
    fn records_what_the_main_was_told() {
        let db = world();
        let armed = arm(&db, &Env::empty(), A, T0, None).unwrap();
        mark_told(&db, armed.id, "armed", T0 + 1.0).unwrap();
        assert_eq!(latest(&db).unwrap().unwrap().told.as_deref(), Some("armed"));
    }

    #[test]
    fn fail_settles_once() {
        let db = world();
        let id = arm(&db, &Env::empty(), A, T0, None).unwrap().id;
        assert!(fail(&db, id, "exit 1", T0, "t").unwrap());
        assert!(!fail(&db, id, "exit 2", T0, "t").unwrap());
        assert_eq!(
            latest(&db).unwrap().unwrap().outcome.as_deref(),
            Some("failed: exit 1")
        );
    }
}
