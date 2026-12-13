//! `overlord doctor`, the replay check and the shadow diff of a COPY of overlord.db (the fact log of
//! `overlord_db::state`), and the host check ([`host`]). The copy check refuses the live db before anything opens it;
//! it never opens the default db on its way in either.

pub mod fix;
pub mod host;

use std::path::{Path, PathBuf};

use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_db::canonical;
use overlord_db::state::{ReplayReport, SeedCounts, rebuild, replay_check, seed_new, shadow_diff};
use serde_json::{Map, Value, json};

/// The diffs and cells the report shows without `--json`.
const SHOWN: usize = 20;

/// The flags of `overlord doctor` on the copy path.
#[derive(Debug, Clone)]
pub struct DoctorArgs {
    /// The overlord.db copy to check.
    pub db: PathBuf,
    /// Append a seed for each row with no fact yet.
    pub seed: bool,
    /// Rebuild the shadow tables from the log when the replay check fails.
    pub repair: bool,
    /// Every diff and cell, not the first 20.
    pub json: bool,
}

/// Check the db at `args.db`: seed new entities first with `--seed`, rebuild the shadow when the replay check fails
/// with `--repair`. `live` is the path refused (the live db, by default `live_db_path(env)`).
pub fn doctor(args: &DoctorArgs, now: f64, env: &Env, live: &Path) -> Result<Value, Error> {
    if canonical(&args.db) == canonical(live) {
        return Err(Error::refused(format!(
            "overlord doctor runs on a copy of overlord.db in this slice, not on {}: copy it with sqlite3 \".backup\", then pass the copy to --db",
            live.display()
        )));
    }
    if !args.db.exists() {
        return Err(Error::refused(format!(
            "{} does not exist: overlord doctor checks a copy of overlord.db, never a new db",
            args.db.display()
        )));
    }
    let db = Db::open(&args.db, env)?;
    let seeded = if args.seed {
        Some(seed_new(&db, now, "overlord doctor --seed")?)
    } else {
        None
    };
    let mut replay = replay_check(&db)?;
    let repaired = args.repair && !replay.ok;
    if repaired {
        rebuild(&db)?;
        replay = replay_check(&db)?;
    }
    let diff = shadow_diff(&db)?;
    let orphaned = orphaned_tokens(&db)?;
    let shown = |len: usize| if args.json { len } else { len.min(SHOWN) };
    let replay_json = replay_report(&replay, shown(replay.diffs.len()));
    let cells: Vec<Value> = diff
        .cells
        .iter()
        .take(shown(diff.cells.len()))
        .map(|c| {
            json!({
                "column": c.column,
                "entity": c.entity,
                "live": c.live,
                "owner": c.owner.as_str(),
                "shadow": c.shadow,
            })
        })
        .collect();
    Ok(json!({
        "orphanedTokens": orphaned_tokens_json(&orphaned, shown(orphaned.len())),
        "repaired": repaired,
        "replay": replay_json,
        "seeded": seeded.map_or(Value::Null, seeded_json),
        "shadow": {
            "byOwner": {
                "unowned": diff.by_owner.unowned,
                "upgrade": diff.by_owner.upgrade,
            },
            "cells": cells,
            "liveOnly": diff.live_only,
            "shadowOnly": diff.shadow_only,
        },
    }))
}

fn replay_report(replay: &ReplayReport, shown: usize) -> Value {
    let mut out = Map::new();
    out.insert(
        "diffs".to_owned(),
        Value::Array(
            replay
                .diffs
                .iter()
                .take(shown)
                .map(|d| json!({"entity": d.entity, "field": d.field.as_str()}))
                .collect(),
        ),
    );
    out.insert("entities".to_owned(), json!(replay.entities));
    out.insert("facts".to_owned(), json!(replay.facts));
    out.insert("ok".to_owned(), json!(replay.ok));
    Value::Object(out)
}

fn seeded_json(counts: SeedCounts) -> Value {
    json!({"upgrade": counts.upgrade})
}
