//! `overlord backup run|list|status|restore` (`crate::backup`); every failure but
//! `status`'s is the verb's `backup: <message>` refusal.

use std::path::Path;

use overlord_core::Error;
use serde_json::Value;

use super::{Ctx, Handler, Output, Registry};
use crate::backup::naming::{SUFFIX, newest_first};
use crate::backup::snapshot::SnapshotSources;
use crate::backup::{as_backup_verb, restore, run_recorded, status, transport};
use crate::config::daemon::backup_target;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("backup run", Handler::sync(|ctx| run(&ctx)))?;
    registry.set("backup list", Handler::sync(|ctx| list(&ctx)))?;
    registry.set("backup status", Handler::sync(|ctx| status_verb(&ctx)))?;
    registry.set("backup restore", Handler::sync(|ctx| restore_verb(&ctx)))?;
    Ok(())
}

/// Back up now, in this shell, from the db this verb opened: `{file, bytes, parts, pruned}`.
fn run(ctx: &Ctx) -> Result<Output, Error> {
    let db = ctx.db()?;
    let sources = SnapshotSources {
        db_file: Some(db.path().to_path_buf()),
        ..SnapshotSources::default()
    };
    let out = run_recorded(
        db,
        &ctx.env,
        ctx.exec.as_ref(),
        ctx.clock.as_ref(),
        None,
        &sources,
    )
    .map_err(as_backup_verb)?;
    Ok(Output::Json(out.json()))
}

/// The archives on the target, newest first.
fn list(ctx: &Ctx) -> Result<Output, Error> {
    let target = backup_target(&ctx.env).map_err(|e| as_backup_verb(e.into()))?;
    let mut names: Vec<String> = transport::list(ctx.exec.as_ref(), &target)
        .map_err(as_backup_verb)?
        .into_iter()
        .filter(|n| n.ends_with(SUFFIX))
        .collect();
    names.sort_by(|a, b| newest_first(a, b));
    Ok(Output::Json(Value::from(names)))
}

fn status_verb(ctx: &Ctx) -> Result<Output, Error> {
    Ok(Output::Json(status(ctx.db()?, &ctx.env)?))
}

/// Decrypt and unpack `--from` into `--to`; touches nothing live.
fn restore_verb(ctx: &Ctx) -> Result<Output, Error> {
    let source = ctx.args.str("source").unwrap_or_default();
    let to = ctx.args.str("to").unwrap_or_default();
    let identity = ctx.args.str("identity").map(Path::new);
    restore(&ctx.env, ctx.exec.as_ref(), source, Path::new(to), identity)
        .map(Output::Json)
        .map_err(as_backup_verb)
}
