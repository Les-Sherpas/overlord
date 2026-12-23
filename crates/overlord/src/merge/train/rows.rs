//! The two tables a train lives in: `merge_train` (one row per train, [`Train`], [`TrainState`]) and
//! `merge_train_member` (one row per carriage, [`Member`]), their row mappers and the queries that read them.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;

use crate::merge::slots::{
    Slot, SlotState, newest_slot_of_pr, slot_label, slot_name, slot_of_no, slot_of_pr,
};

/// One slot a train carries, as its `merge_train_member` row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub repo: String,
    /// The train's row (`merge_train.id`): what a carriage hangs off, whether or not the train has a pull request.
    pub train_id: i64,
    /// The train's pull request, `None` while the train is only declared.
    pub train_pr: Option<i64>,
    pub slot_no: i64,
    /// The carried slot's pull request, absent while only ordered.
    pub pr: Option<i64>,
    pub pos: i64,
    /// The carried pull request's head when the train took it: what the train branch contains of it.
    pub head_sha: String,
    /// The slot's own head, which may have changed without changing what the train contains.
    attached_head: Option<String>,
    /// Row incarnation: a drop and re-add may restore every other field.
    added_ts_bits: u64,
}

impl Member {
    /// The carried slot ([`slot_label`]).
    pub fn label(&self) -> String {
        slot_label(self.slot_no)
    }

    /// The carried pull request ([`slot_name`]).
    pub fn name(&self) -> String {
        slot_name(&self.repo, self.pr)
    }

    /// The train ([`train_name`]).
    pub fn train_name(&self) -> String {
        train_name(&self.repo, self.train_pr)
    }

    pub(in crate::merge) fn matches_attachment(&self, slot: &Slot) -> bool {
        self.repo.eq_ignore_ascii_case(&slot.repo)
            && self.pr == slot.pr
            && self.attached_head.as_deref() == Some(slot.head_sha.as_str())
    }
}

/// `owner/repo#n`: a train, or `owner/repo (assembling)` while it has no pull request.
pub fn train_name(repo: &str, train_pr: Option<i64>) -> String {
    match train_pr {
        Some(pr) => format!("{repo}#{pr}"),
        None => format!("{repo} (assembling)"),
    }
}

/// The train's pull request number a `merged-in-train` event's detail names: the detail is
/// `{train_name} {sha}` ([`Member::train_name`]), so `owner/repo#n abc123` gives `n`; `None` for an
/// assembling train or a detail of another shape.
pub fn merged_in_train_number(detail: &str) -> Option<&str> {
    let name = detail.split_whitespace().next()?;
    Some(name.rsplit_once('#')?.1)
}

fn member_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    Ok(Member {
        repo: row.get(0)?,
        train_pr: row.get(1)?,
        train_id: row.get(2)?,
        slot_no: row.get(3)?,
        pr: row.get(4)?,
        pos: row.get(5)?,
        head_sha: row.get(6)?,
        added_ts_bits: row.get::<_, f64>(7)?.to_bits(),
        attached_head: row.get(8)?,
    })
}

/// A member row with its train's pull request resolved, whatever the train is.
const MEMBER_COLUMNS: &str =
    "m.repo, t.train_pr, m.train_id, m.slot_no, s.pr, m.pos, m.head_sha, m.added_ts, s.head_sha";
const MEMBER_FROM: &str = "merge_train_member m
    JOIN merge_train t ON t.workspace = m.workspace AND t.id = m.train_id
    LEFT JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no";

/// The pull requests train `repo#train_pr` carries now, in the order its branch merged them on.
pub fn carried_prs(db: &Db, key: &str, repo: &str, train_pr: i64) -> Result<Vec<i64>, Error> {
    Ok(members_of(db, key, repo, train_pr)?
        .into_iter()
        .filter_map(|m| m.pr)
        .collect())
}

/// The slots the train `train_id` names carries now, in order: a declared train's too.
pub fn carried_slots_of_train(db: &Db, key: &str, train_id: i64) -> Result<Vec<i64>, Error> {
    Ok(members_of_train(db, key, train_id)?
        .into_iter()
        .map(|m| m.slot_no)
        .collect())
}

/// The active members (`ended_ts IS NULL`) of the workspace `?1` that `filter` (an SQL term over `m` and `t`, its
/// parameters from `?2` on) keeps, in `order`.
fn active_members_where(
    db: &Db,
    filter: &str,
    args: &[&dyn rusqlite::ToSql],
    order: &str,
) -> Result<Vec<Member>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM}
         WHERE m.workspace=?1{filter} AND m.ended_ts IS NULL ORDER BY {order}"
    ))?;
    let rows = stmt
        .query_map(args, member_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Whether this exact carriage still rides the train on its original local attachment.
pub(in crate::merge) fn member_matches(db: &Db, key: &str, member: &Member) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM}
             WHERE m.workspace=?1 AND m.train_id=?2 AND m.slot_no=?3 AND m.ended_ts IS NULL"
            ),
            params![key, member.train_id, member.slot_no],
            member_of,
        )
        .optional()?
        .as_ref()
        == Some(member))
}

/// The active members of train `repo#train_pr`, in order.
pub fn members_of(db: &Db, key: &str, repo: &str, train_pr: i64) -> Result<Vec<Member>, Error> {
    active_members_where(
        db,
        " AND m.repo=lower(?2) AND t.train_pr=?3",
        &[&key, &repo, &train_pr],
        "m.pos",
    )
}

/// The active members of the train `train_id` names, in order; a train with no pull request has them too.
pub fn members_of_train(db: &Db, key: &str, train_id: i64) -> Result<Vec<Member>, Error> {
    active_members_where(db, " AND m.train_id=?2", &[&key, &train_id], "m.pos")
}

/// Every active member of the workspace's trains, by train then order.
pub fn active_members(db: &Db, key: &str) -> Result<Vec<Member>, Error> {
    active_members_where(db, "", &[&key], "m.repo, m.train_id, m.pos")
}

/// The slots riding a train now, on every base of the workspace.
pub fn carried_slot_rows(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut out = Vec::new();
    for m in active_members(db, key)? {
        if let Some(s) = slot_of_no(db, key, m.slot_no)? {
            out.push(s);
        }
    }
    Ok(out)
}

/// The merged slots whose patch landed with a train: their own pull request may still be open and redundant, so a
/// work ticket that waits on one says it landed instead of waiting on nothing.
pub fn landed_slot_rows(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT DISTINCT s.slot_no FROM merge_train_member m
           JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no
          WHERE m.workspace=?1 AND m.landed_sha IS NOT NULL",
    )?;
    let named = stmt
        .query_map([key], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::new();
    for slot_no in named {
        if let Some(s) = slot_of_no(db, key, slot_no)?.filter(|s| s.state == SlotState::Merged) {
            out.push(s);
        }
    }
    Ok(out)
}

/// The train that carries slot `slot_no` now, a declared one too.
pub fn carrying_slot(db: &Db, key: &str, slot_no: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS_T} FROM merge_train t
                 JOIN merge_train_member m ON m.workspace = t.workspace AND m.train_id = t.id
                 WHERE t.workspace=?1 AND m.slot_no=?2 AND m.ended_ts IS NULL"
            ),
            params![key, slot_no],
            train_row,
        )
        .optional()?)
}

/// The train that carries `repo#pr` now, a declared one too.
pub fn carrying(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Train>, Error> {
    let Some(s) = slot_of_pr(db, key, repo, pr)? else {
        return Ok(None);
    };
    carrying_slot(db, key, s.slot_no)
}

/// The train pull request that carries `repo#pr` now; `None` for a carriage of a declared train, which has none yet.
pub fn carried_by(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<i64>, Error> {
    Ok(carrying(db, key, repo, pr)?.and_then(|t| t.train_pr))
}

/// What landed the carriage of slot `slot_no`: the train's pull request and the commit the train merged as. `None`
/// while the carriage has not landed, so a rewritten squash still says which train's merge carried its patch.
pub fn landed_member(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
) -> Result<Option<(Option<i64>, String, f64)>, Error> {
    let Some(s) = slot_of_pr(db, key, repo, pr)?.or(newest_slot_of_pr(db, key, repo, pr)?) else {
        return Ok(None);
    };
    landed_of_slot(db, key, s.slot_no)
}

/// [`landed_member`] for one slot.
pub fn landed_of_slot(
    db: &Db,
    key: &str,
    slot_no: i64,
) -> Result<Option<(Option<i64>, String, f64)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT t.train_pr, m.landed_sha, m.landed_ts FROM merge_train_member m
             JOIN merge_train t ON t.workspace = m.workspace AND t.id = m.train_id
             WHERE m.workspace=?1 AND m.slot_no=?2 AND m.landed_sha IS NOT NULL
             ORDER BY m.landed_ts DESC LIMIT 1",
            params![key, slot_no],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
}

/// How train `train_id` last held slot `slot_no`: `None` when it never took it, else whether the row is still active
/// and the outcome it ended with.
pub(super) fn row_of_train(
    db: &Db,
    key: &str,
    train_id: i64,
    slot_no: i64,
) -> Result<Option<(bool, Option<String>)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT ended_ts IS NULL, outcome FROM merge_train_member
             WHERE workspace=?1 AND train_id=?2 AND slot_no=?3",
            params![key, train_id, slot_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// The pull requests of the workspace merged in a train, by lower-cased `https://github.com/<repo>/pull/<n>`, with the
/// commit their train merged as: closed on GitHub with a comment, they count as merged for whoever waits on them. A
/// carriage's own row says which commit landed its patch; the log is the fallback for a row written before it did.
pub fn merged_in_train_commits(db: &Db, key: &str) -> Result<HashMap<String, String>, Error> {
    let mut out: HashMap<String, String> = HashMap::new();
    let mut landed = db.conn().prepare(
        "SELECT s.repo, s.pr, m.landed_sha FROM merge_train_member m
           JOIN merge_slot s ON s.workspace = m.workspace AND s.slot_no = m.slot_no
          WHERE m.workspace=?1 AND m.landed_sha IS NOT NULL AND s.pr IS NOT NULL",
    )?;
    let rows = landed
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (repo, pr, sha) in rows {
        out.insert(
            format!("https://github.com/{repo}/pull/{pr}").to_lowercase(),
            sha,
        );
    }
    let mut stmt = db.conn().prepare(
        "SELECT s.repo, s.pr, e.detail FROM merge_event e
           JOIN merge_slot s ON s.workspace = e.workspace AND s.slot_no = e.slot_no
          WHERE e.workspace=?1 AND e.kind='merged-in-train' AND s.pr IS NOT NULL",
    )?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (repo, pr, detail) in rows {
        let Some(sha) = detail.split_whitespace().last() else {
            continue;
        };
        out.insert(
            format!("https://github.com/{repo}/pull/{pr}").to_lowercase(),
            sha.to_owned(),
        );
    }
    Ok(out)
}

/// `merge_train.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TrainState {
    /// Declared by its driver, no pull request yet: what it carries is recorded and visible, and none of it is called
    /// until the train's own slot is attached and ready.
    Assembling,
    /// Its pull request exists: an ordinary slot, one call merges everything it carries.
    Live,
    /// Its pull request merged; what it carried settles against the commit it merged as.
    Merged,
    /// Ended without merging: what it carried is `ready` again on its own head.
    Ended,
}

impl TrainState {
    pub const ALL: [TrainState; 4] = [
        TrainState::Assembling,
        TrainState::Live,
        TrainState::Merged,
        TrainState::Ended,
    ];

    /// The open states as an SQL list, for `state IN {OPEN_SQL}`: the states [`TrainState::is_open`] accepts.
    pub const OPEN_SQL: &'static str = "('assembling','live')";

    pub const fn as_str(self) -> &'static str {
        match self {
            TrainState::Assembling => "assembling",
            TrainState::Live => "live",
            TrainState::Merged => "merged",
            TrainState::Ended => "ended",
        }
    }

    fn parse(text: &str) -> Option<TrainState> {
        TrainState::ALL.into_iter().find(|s| s.as_str() == text)
    }

    /// Still a train a verb may change: declared, or holding its own slot.
    pub const fn is_open(self) -> bool {
        matches!(self, TrainState::Assembling | TrainState::Live)
    }
}

/// One `merge_train` row: a merge train, from the moment its driver declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct Train {
    pub id: i64,
    pub workspace: String,
    pub repo: String,
    pub base: String,
    /// The session that declared it and builds the train branch.
    pub driver: String,
    pub state: TrainState,
    /// Its pull request, `None` until the driver attaches it to its slot.
    pub train_pr: Option<i64>,
    /// Its own slot, once the driver ordered one.
    pub slot_no: Option<i64>,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
    pub note: Option<String>,
}

impl Train {
    /// [`train_name`].
    pub fn name(&self) -> String {
        train_name(&self.repo, self.train_pr)
    }

    /// `#20` for a train that has its pull request, `(assembling)` for one that does not: how a carriage's note and
    /// the panel say which train it rides.
    pub fn label(&self) -> String {
        match self.train_pr {
            Some(pr) => format!("#{pr}"),
            None => "(assembling)".to_owned(),
        }
    }

    /// The train as a slot, for its notices: the driver's slot while it has none (a declared train is told through
    /// the driver's name alone).
    pub fn driver_slot(&self) -> Slot {
        Slot {
            workspace: self.workspace.clone(),
            slot_no: self.slot_no.unwrap_or(0),
            repo: self.repo.clone(),
            base: self.base.clone(),
            slug: String::new(),
            session: self.driver.clone(),
            pr: self.train_pr,
            head_sha: String::new(),
            state: match self.state {
                TrainState::Assembling => SlotState::Ordered,
                TrainState::Live => SlotState::Preparing,
                TrainState::Merged => SlotState::Merged,
                TrainState::Ended => SlotState::Cancelled,
            },
            areas: Vec::new(),
            size: crate::merge::slots::Size::Medium,
            eta_minutes: None,
            depends: Vec::new(),
            note: self.note.clone(),
            called_ts: None,
            expires_ts: None,
            call_ttl_minutes: None,
            ordered_ts: self.created_ts,
            updated_ts: self.updated_ts,
            default_base: String::new(),
            hold: None,
        }
    }
}

const TRAIN_COLUMNS: &str = "id, workspace, repo, base, driver, state, train_pr, slot_no, created_ts, updated_ts, \
                             ended_ts, note";
const TRAIN_COLUMNS_T: &str = "t.id, t.workspace, t.repo, t.base, t.driver, t.state, t.train_pr, t.slot_no, \
                               t.created_ts, t.updated_ts, t.ended_ts, t.note";

fn train_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Train> {
    let state: String = r.get(5)?;
    let state = TrainState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            5,
            rusqlite::types::Type::Text,
            format!("unknown merge_train.state: {state}").into(),
        )
    })?;
    Ok(Train {
        id: r.get(0)?,
        workspace: r.get(1)?,
        repo: r.get(2)?,
        base: r.get(3)?,
        driver: r.get(4)?,
        state,
        train_pr: r.get(6)?,
        slot_no: r.get(7)?,
        created_ts: r.get(8)?,
        updated_ts: r.get(9)?,
        ended_ts: r.get(10)?,
        note: r.get(11)?,
    })
}

/// The train `id` names.
pub fn train_of_id(db: &Db, key: &str, id: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {TRAIN_COLUMNS} FROM merge_train WHERE workspace=?1 AND id=?2"),
            params![key, id],
            train_row,
        )
        .optional()?)
}

/// The train pull request `repo#pr` is the train of.
pub fn train_of_pr(db: &Db, key: &str, repo: &str, pr: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS} FROM merge_train
                 WHERE workspace=?1 AND repo=lower(?2) AND train_pr=?3"
            ),
            params![key, repo, pr],
            train_row,
        )
        .optional()?)
}

/// The train whose own slot is `slot_no`.
pub fn train_of_slot_no(db: &Db, key: &str, slot_no: i64) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {TRAIN_COLUMNS} FROM merge_train WHERE workspace=?1 AND slot_no=?2"),
            params![key, slot_no],
            train_row,
        )
        .optional()?)
}

/// The trains still open (declared or holding their pull request), oldest first.
pub fn open_trains_of(db: &Db, key: &str) -> Result<Vec<Train>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {TRAIN_COLUMNS} FROM merge_train
         WHERE workspace=?1 AND state IN {open} ORDER BY id",
        open = TrainState::OPEN_SQL,
    ))?;
    let rows = stmt
        .query_map([key], train_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The train `driver` declared and has not ended on `repo`'s `base`: what a declaration refuses to double.
pub fn assembling_of(
    db: &Db,
    key: &str,
    repo: &str,
    base: &str,
    driver: &str,
) -> Result<Option<Train>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {TRAIN_COLUMNS} FROM merge_train
                 WHERE workspace=?1 AND repo=lower(?2) AND base=?3 AND driver=?4 AND state='{assembling}'",
                assembling = TrainState::Assembling.as_str(),
            ),
            params![key, repo, base, driver],
            train_row,
        )
        .optional()?)
}
