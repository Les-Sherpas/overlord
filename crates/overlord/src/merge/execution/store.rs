//! Durable lane state, operation history and identity claims. Policy owns the outer transaction.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::types::{FromSqlError, Type, ValueRef};
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use serde::{Serialize, de::DeserializeOwned};

use super::contract::{BranchRef, ClaimKey, Forge, GroupId, LaneKey, OperationId, RepoId};

pub(super) fn lane<T: DeserializeOwned>(db: &Db, lane: &LaneKey) -> Result<Option<T>, Error> {
    read_record(
        db,
        "SELECT record FROM merge_execution_lanes WHERE forge = ?1 AND repo = ?2 AND target = ?3",
        params![lane.forge.key(), lane.repo.get(), lane.target.as_str()],
    )
}

pub(super) fn lane_id(db: &Db, lane: &LaneKey) -> Result<i64, Error> {
    Ok(db.conn().query_row(
        "SELECT id FROM merge_execution_lanes WHERE forge = ?1 AND repo = ?2 AND target = ?3",
        params![lane.forge.key(), lane.repo.get(), lane.target.as_str()],
        |row| row.get(0),
    )?)
}

pub(super) fn lanes<T: DeserializeOwned>(db: &Db) -> Result<Vec<(LaneKey, T)>, Error> {
    let mut statement = db.conn().prepare(
        "SELECT forge, repo, target, record FROM merge_execution_lanes ORDER BY forge, repo, target",
    )?;
    let mut rows = statement.query([])?;
    let mut lanes = Vec::new();
    while let Some(row) = rows.next()? {
        let lane = LaneKey {
            forge: Forge::parse(text(row, 0)?)?,
            repo: RepoId::parse(row.get(1)?)?,
            target: BranchRef::parse(text(row, 2)?)?,
        };
        lanes.push((lane, decode_record(row, 3)?));
    }
    Ok(lanes)
}

pub(super) fn put_lane<T: Serialize>(db: &Db, lane: &LaneKey, value: &T) -> Result<(), Error> {
    writer(db)?.execute(
        "INSERT INTO merge_execution_lanes (forge, repo, target, record) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (forge, repo, target) DO UPDATE SET record = excluded.record",
        params![
            lane.forge.key(),
            lane.repo.get(),
            lane.target.as_str(),
            serde_json::to_string(value)?,
        ],
    )?;
    Ok(())
}

// A lookup crosses targets so that reusing a key after a retarget finds the original binding.
// The caller must compare that binding before treating the operation as a replay.
pub(super) fn operation<T: DeserializeOwned>(
    db: &Db,
    lane: &LaneKey,
    id: &OperationId,
) -> Result<Option<T>, Error> {
    read_record(
        db,
        "SELECT record FROM merge_execution_operations
         WHERE forge = ?1 AND repo = ?2 AND operation_id = ?3",
        params![lane.forge.key(), lane.repo.get(), id.as_str()],
    )
}

pub(super) fn insert_operation<T: Serialize>(
    db: &Db,
    lane: &LaneKey,
    id: &OperationId,
    value: &T,
) -> Result<(), Error> {
    writer(db)?.execute(
        "INSERT INTO merge_execution_operations (forge, repo, operation_id, target, record)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            lane.forge.key(),
            lane.repo.get(),
            id.as_str(),
            lane.target.as_str(),
            serde_json::to_string(value)?,
        ],
    )?;
    Ok(())
}

pub(super) fn put_operation<T: Serialize>(
    db: &Db,
    lane: &LaneKey,
    id: &OperationId,
    value: &T,
) -> Result<(), Error> {
    let changed = writer(db)?.execute(
        "UPDATE merge_execution_operations SET record = ?5
         WHERE forge = ?1 AND repo = ?2 AND operation_id = ?3 AND target = ?4",
        params![
            lane.forge.key(),
            lane.repo.get(),
            id.as_str(),
            lane.target.as_str(),
            serde_json::to_string(value)?,
        ],
    )?;
    if changed == 0 {
        return Err(Error::internal(
            "cannot update an execution operation not recorded on this lane",
        ));
    }
    Ok(())
}

pub(super) fn operation_ids(db: &Db, lane: &LaneKey) -> Result<Vec<OperationId>, Error> {
    let mut statement = db.conn().prepare(
        "SELECT operation_id FROM merge_execution_operations
         WHERE forge = ?1 AND repo = ?2 AND target = ?3 ORDER BY operation_id",
    )?;
    let mut rows = statement.query(params![
        lane.forge.key(),
        lane.repo.get(),
        lane.target.as_str(),
    ])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(OperationId::parse(text(row, 0)?)?);
    }
    Ok(ids)
}

pub(super) fn group_ids(db: &Db, lane: &LaneKey) -> Result<Vec<GroupId>, Error> {
    let mut statement = db.conn().prepare(
        "SELECT group_id FROM merge_execution_groups
         WHERE forge = ?1 AND repo = ?2 AND target = ?3 ORDER BY group_id",
    )?;
    let mut rows = statement.query(params![
        lane.forge.key(),
        lane.repo.get(),
        lane.target.as_str()
    ])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(GroupId::parse(text(row, 0)?)?);
    }
    Ok(ids)
}

// Like operation IDs, group IDs retain their binding when requested on a different target.
pub(super) fn group<T: DeserializeOwned>(
    db: &Db,
    key: &LaneKey,
    id: &GroupId,
) -> Result<Option<T>, Error> {
    read_record(
        db,
        "SELECT record FROM merge_execution_groups
         WHERE forge = ?1 AND repo = ?2 AND group_id = ?3",
        params![key.forge.key(), key.repo.get(), id.as_str()],
    )
}

pub(super) fn put_group<T: Serialize>(
    db: &Db,
    key: &LaneKey,
    id: &GroupId,
    value: &T,
) -> Result<(), Error> {
    let changed = writer(db)?.execute(
        "INSERT INTO merge_execution_groups (forge, repo, group_id, target, record)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (forge, repo, group_id) DO UPDATE SET record = excluded.record
         WHERE merge_execution_groups.target = excluded.target",
        params![
            key.forge.key(),
            key.repo.get(),
            id.as_str(),
            key.target.as_str(),
            serde_json::to_string(value)?,
        ],
    )?;
    if changed == 0 {
        return Err(Error::internal(
            "cannot rebind an execution group to a different target",
        ));
    }
    Ok(())
}

pub(super) fn claim<T: DeserializeOwned>(
    db: &Db,
    forge: Forge,
    key: &ClaimKey,
) -> Result<Option<T>, Error> {
    read_record(
        db,
        "SELECT record FROM merge_execution_claims WHERE forge = ?1 AND identity = ?2",
        params![forge.key(), serde_json::to_string(key)?],
    )
}

pub(super) fn put_claim<T: Serialize>(
    db: &Db,
    forge: Forge,
    key: &ClaimKey,
    value: &T,
) -> Result<(), Error> {
    writer(db)?.execute(
        "INSERT INTO merge_execution_claims (forge, identity, record) VALUES (?1, ?2, ?3)
         ON CONFLICT (forge, identity) DO UPDATE SET record = excluded.record",
        params![
            forge.key(),
            serde_json::to_string(key)?,
            serde_json::to_string(value)?,
        ],
    )?;
    Ok(())
}

// Only active claims can be released. Policy keeps retired claims as tombstones.
pub(super) fn delete_claim(db: &Db, forge: Forge, key: &ClaimKey) -> Result<(), Error> {
    writer(db)?.execute(
        "DELETE FROM merge_execution_claims WHERE forge = ?1 AND identity = ?2",
        params![forge.key(), serde_json::to_string(key)?],
    )?;
    Ok(())
}

fn writer(db: &Db) -> Result<&Connection, Error> {
    if !db.in_transaction() {
        return Err(Error::internal("merge execution writes require Db::tx"));
    }
    Ok(db.conn())
}

fn read_record<T: DeserializeOwned>(
    db: &Db,
    sql: &str,
    params: impl Params,
) -> Result<Option<T>, Error> {
    Ok(db
        .conn()
        .query_row(sql, params, |row| decode_record(row, 0))
        .optional()?)
}

fn text_bytes<'row>(row: &'row Row<'_>, column: usize) -> rusqlite::Result<&'row [u8]> {
    match row.get_ref(column)? {
        ValueRef::Text(bytes) => Ok(bytes),
        value => Err(rusqlite::Error::FromSqlConversionFailure(
            column,
            value.data_type(),
            Box::new(FromSqlError::InvalidType),
        )),
    }
}

fn text<'row>(row: &'row Row<'_>, column: usize) -> rusqlite::Result<&'row str> {
    std::str::from_utf8(text_bytes(row, column)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

fn decode_record<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    serde_json::from_slice(text_bytes(row, column)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}
