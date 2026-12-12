//! `src/memory/**`: the workspace's memory, by `memory.backend`. `local` (the default) is an in-process hybrid index
//! over the workspace's own records in overlord's SQLite file: [`corpus`] says what is indexed, [`store`] keeps it
//! (`memory_docs`, `memory_fts`), [`embed`] and [`local_model`] turn text into vectors, [`recall`] searches (BM25 and
//! cosine KNN fused by Reciprocal Rank Fusion, then an optional cross-encoder rerank) and [`index`] keeps the index
//! caught up. `hindsight` is the remote bank of `crate::hindsight`; `off` does nothing. [`hooks`] routes the swarm's
//! memory hooks by the backend.

pub mod browse;
pub mod corpus;
pub mod embed;
pub mod hooks;
pub mod index;
pub mod local_model;
pub mod query;
pub mod recall;
pub mod store;

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::{MEMORY_BACKEND, MEMORY_BACKEND_DEFAULT, MEMORY_BACKENDS};
use crate::store::stored::stored_choice;

/// Where a workspace's memory lives (`memory.backend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Off,
    Local,
    Hindsight,
}

/// Workspace `key`'s `memory.backend`; a value no longer valid reads as the default, `local`.
pub fn backend(db: &Db, key: &str) -> Result<Backend, Error> {
    Ok(
        match stored_choice(
            db,
            key,
            MEMORY_BACKEND,
            MEMORY_BACKENDS,
            MEMORY_BACKEND_DEFAULT,
        )? {
            "off" => Backend::Off,
            "hindsight" => Backend::Hindsight,
            _ => Backend::Local,
        },
    )
}

/// What a `memory` verb answers while the backend is off.
pub fn refused_off() -> Error {
    Error::refused(format!(
        "{MEMORY_BACKEND} is off for this workspace: nothing is indexed or recalled. Set it to local or hindsight to use memory"
    ))
}

/// A test db holding one workspace, `/w`.
#[cfg(test)]
pub(crate) fn test_db() -> (Db, String) {
    let db = overlord_db::testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1)",
            [],
        )
        .ok();
    (db, "/w".to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::stored::store_value;

    #[test]
    fn the_backend_defaults_to_local_and_reads_what_is_stored() {
        let (db, key) = test_db();
        assert_eq!(backend(&db, &key).unwrap(), Backend::Local);
        for (value, want) in [
            ("off", Backend::Off),
            ("hindsight", Backend::Hindsight),
            ("local", Backend::Local),
            ("bogus", Backend::Local),
        ] {
            store_value(&db, &key, MEMORY_BACKEND, value, 0.0).unwrap();
            assert_eq!(backend(&db, &key).unwrap(), want, "{value}");
        }
    }
}
