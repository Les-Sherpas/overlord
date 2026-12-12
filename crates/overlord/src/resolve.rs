//! Which workspace a keyed verb acts on. `--project` (a key, or a workspace name
//! looked up in the db), else the `OVERLORD_KEY` an rpc child was started with (`bind::session_identity`, which needs
//! `OVERLORD_SESSION` too). No default and no guessing: neither, or an unknown name, is refused. A workspace never reads
//! another key's rows.

use overlord_core::json::repr;
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension;

use crate::bind::session_identity;

/// The workspace key `--project` names, else the session's; or the refusal a keyed verb prints before it runs.
pub fn workspace_of(db: &Db, project: Option<&str>, env: &Env) -> Result<String, Error> {
    match project.filter(|p| !p.is_empty()) {
        Some(key) if key.starts_with('/') => Ok(key.to_owned()),
        Some(name) => db
            .conn()
            .query_row("SELECT key FROM workspaces WHERE name=?", [name], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or_else(|| {
                Error::refused(format!(
                    "no workspace named {}: keys start with '/'; `overlord workspaces` lists both",
                    repr(name)
                ))
            }),
        None => session_identity(env).map(|who| who.workspace).ok_or_else(|| {
            Error::refused(
                "no workspace key: pass --project <key or name>, or run from a workspace's session",
            )
        }),
    }
}
