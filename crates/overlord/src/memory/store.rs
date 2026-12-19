//! `memory_docs` and its FTS5 index `memory_fts` (migration 50): the local memory's rows. [`sync`] makes one slice of
//! a workspace's docs (a source, or the refs under a prefix) exactly a given list, keeping the embedding of every chunk
//! whose text did not change; the readers serve [`super::recall`].

use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::json::stringify;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde_json::Value;

use super::corpus::{Doc, Source};
use super::query::{decode, encode};

/// What one [`sync`] changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncCount {
    pub inserted: usize,
    pub updated: usize,
    pub deleted: usize,
}

impl SyncCount {
    pub fn add(&mut self, other: SyncCount) {
        self.inserted += other.inserted;
        self.updated += other.updated;
        self.deleted += other.deleted;
    }
}

/// A stored doc as a recall shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDoc {
    pub id: i64,
    pub source: String,
    pub reference: String,
    pub text: String,
    pub tags: Vec<String>,
    pub ts: f64,
}

/// A stored doc as [`sync`] compares it.
struct Existing {
    id: i64,
    text: String,
    tags: String,
    ts: f64,
}

/// Make workspace `key`'s docs of `source` whose ref starts with `prefix` (`""`: all of them) exactly `docs`, in one
/// transaction: a new ref is inserted, a ref whose text changed is updated and its embedding cleared (the index embeds
/// it again), a ref whose tags or time alone changed keeps its embedding, a ref not in `docs` is deleted. Every doc
/// must be of `source` and under `prefix`.
pub fn sync(
    db: &Db,
    key: &str,
    source: Source,
    prefix: &str,
    docs: &[Doc],
) -> Result<SyncCount, Error> {
    db.tx(|conn| {
        let mut existing: HashMap<String, Existing> = HashMap::new();
        {
            // An exact, case-sensitive prefix: `LIKE` ignores ASCII case, so `foo#` would match `Foo#0`.
            let mut stmt = conn.prepare(
                "SELECT id, ref, text, tags, ts FROM memory_docs
                 WHERE workspace=?1 AND source=?2 AND substr(ref, 1, length(?3)) = ?3",
            )?;
            let rows = stmt.query_map(params![key, source.as_str(), prefix], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    Existing {
                        id: r.get(0)?,
                        text: r.get(2)?,
                        tags: r.get(3)?,
                        ts: r.get(4)?,
                    },
                ))
            })?;
            for row in rows {
                let (reference, found) = row?;
                existing.insert(reference, found);
            }
        }
        let mut count = SyncCount::default();
        for doc in docs {
            let tags = stringify(&Value::from(doc.tags.clone()));
            match existing.remove(&doc.reference) {
                None => {
                    conn.execute(
                        "INSERT INTO memory_docs (workspace, source, ref, text, tags, ts) VALUES (?, ?, ?, ?, ?, ?)",
                        params![key, source.as_str(), doc.reference, doc.text, tags, doc.ts],
                    )?;
                    count.inserted += 1;
                }
                Some(old) if old.text != doc.text => {
                    conn.execute(
                        "UPDATE memory_docs SET text=?, tags=?, ts=?, embedding=NULL, embedding_model=NULL WHERE id=?",
                        params![doc.text, tags, doc.ts, old.id],
                    )?;
                    count.updated += 1;
                }
                Some(old) if old.tags != tags || old.ts.total_cmp(&doc.ts).is_ne() => {
                    conn.execute(
                        "UPDATE memory_docs SET tags=?, ts=? WHERE id=?",
                        params![tags, doc.ts, old.id],
                    )?;
                }
                Some(_) => {}
            }
        }
        for old in existing.into_values() {
            conn.execute("DELETE FROM memory_docs WHERE id=?", [old.id])?;
            count.deleted += 1;
        }
        Ok::<_, Error>(count)
    })
}

/// Drop the workspace's **session** docs past its newest `session_docs_max`, oldest first, returning how many went.
///
/// A transcript is the one unbounded source: it grows with every session the fleet runs, and its docs (chunked to
/// [`super::corpus::CHUNK_CHARS`]) each cost a 1 536-byte vector, so they are 77 % of the corpus and its whole growth
/// rate. The cap bounds the source; keeping the *newest* is what makes it workable, since what a session wants back is
/// the conversation it just had.
///
/// Nothing else is touched: `subject`, `note` and `retain` docs are the curated records a recall is for, and
/// the whole of what `browse::undeletable` protects. No rule here reads `embedding` — the delete is one indexed range
/// walk on `(workspace, source, ts)` (`memory_docs_by_source_ts`), never a vector load.
pub fn prune(db: &Db, key: &str, session_docs_max: usize) -> Result<usize, Error> {
    let limit = i64::try_from(session_docs_max).unwrap_or(i64::MAX);
    Ok(db.conn().execute(
        "DELETE FROM memory_docs WHERE workspace=?1 AND source=?2 AND id NOT IN (
            SELECT id FROM memory_docs WHERE workspace=?1 AND source=?2 ORDER BY ts DESC, id DESC LIMIT ?3)",
        params![key, Source::Session.as_str(), limit],
    )?)
}

/// Up to `limit` of the workspace's docs whose embedding is missing or was computed by another model than `model`,
/// oldest first: `(id, text)`.
pub fn pending(db: &Db, key: &str, model: &str, limit: usize) -> Result<Vec<(i64, String)>, Error> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = db.conn().prepare(
        "SELECT id, text FROM memory_docs WHERE workspace=? AND (embedding IS NULL OR embedding_model IS NOT ?)
         ORDER BY id LIMIT ?",
    )?;
    let rows = stmt
        .query_map(params![key, model, limit], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// How many of the workspace's docs [`pending`] would still give.
pub fn pending_count(db: &Db, key: &str, model: &str) -> Result<usize, Error> {
    let n: i64 = db.conn().query_row(
        "SELECT count(*) FROM memory_docs WHERE workspace=? AND (embedding IS NULL OR embedding_model IS NOT ?)",
        params![key, model],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Store doc `id`'s unit vector, computed by `model`, when its text is still `text` (a sync since the read cleared it).
pub fn set_embedding(
    db: &Db,
    id: i64,
    text: &str,
    model: &str,
    vector: &[f32],
) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE memory_docs SET embedding=?, embedding_model=? WHERE id=? AND text=?",
        params![encode(vector), model, id, text],
    )?;
    Ok(changed == 1)
}

/// The keyword side of a recall: the workspace's docs matching FTS5 query `expr`, best `bm25()` first (SQLite's bm25
/// is negative, lower is better): `(id, bm25)`.
pub fn lexical(db: &Db, key: &str, expr: &str, limit: usize) -> Result<Vec<(i64, f64)>, Error> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = db.conn().prepare(
        "SELECT memory_fts.rowid, bm25(memory_fts) FROM memory_fts JOIN memory_docs d ON d.id = memory_fts.rowid
         WHERE memory_fts MATCH ? AND d.workspace = ? ORDER BY bm25(memory_fts), memory_fts.rowid LIMIT ?",
    )?;
    let rows = stmt
        .query_map(params![expr, key, limit], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Every vector of the workspace's docs embedded by `model`: `(id, vector)`. Brute force is the KNN: thousands of
/// 384-dimension vectors score in a millisecond.
pub fn vectors(db: &Db, key: &str, model: &str) -> Result<Vec<(i64, Vec<f32>)>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT id, embedding FROM memory_docs WHERE workspace=? AND embedding_model=? AND embedding IS NOT NULL",
    )?;
    let rows = stmt
        .query_map(params![key, model], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, blob)| decode(&blob).map(|v| (id, v)))
        .collect())
}

/// Doc `id` of workspace `key`, as a recall shows it.
pub fn doc(db: &Db, key: &str, id: i64) -> Result<Option<StoredDoc>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT id, source, ref, text, tags, ts FROM memory_docs WHERE workspace=? AND id=?",
            params![key, id],
            |r| {
                let tags: String = r.get(4)?;
                Ok(StoredDoc {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    reference: r.get(2)?,
                    text: r.get(3)?,
                    tags: serde_json::from_str(&tags).unwrap_or_default(),
                    ts: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// Per source: the workspace's docs and how many of them carry a vector by `model`.
pub fn counts(
    db: &Db,
    key: &str,
    model: Option<&str>,
) -> Result<Vec<(&'static str, usize, usize)>, Error> {
    let mut out = Vec::new();
    for source in Source::ALL {
        let (docs, embedded): (i64, i64) = db.conn().query_row(
            "SELECT count(*), count(CASE WHEN embedding IS NOT NULL AND embedding_model IS ? THEN 1 END)
             FROM memory_docs WHERE workspace=? AND source=?",
            params![model, key, source.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        out.push((
            source.as_str(),
            usize::try_from(docs).unwrap_or(0),
            usize::try_from(embedded).unwrap_or(0),
        ));
    }
    Ok(out)
}

/// The size and mtime a session transcript had when it was last indexed.
pub fn file_seen(db: &Db, key: &str, path: &str) -> Result<Option<(i64, f64)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT size, mtime FROM memory_files WHERE workspace=? AND path=?",
            params![key, path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Record that transcript `path` was indexed at `size` and `mtime`.
pub fn set_file_seen(db: &Db, key: &str, path: &str, size: i64, mtime: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO memory_files (workspace, path, size, mtime) VALUES (?, ?, ?, ?)
         ON CONFLICT (workspace, path) DO UPDATE SET size=excluded.size, mtime=excluded.mtime",
        params![key, path, size, mtime],
    )?;
    Ok(())
}

/// The transcripts the workspace indexed.
pub fn files(db: &Db, key: &str) -> Result<Vec<String>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT path FROM memory_files WHERE workspace=? ORDER BY path")?;
    let rows = stmt
        .query_map([key], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Forget transcript `path`: its cursor (its docs go through [`sync`]).
pub fn forget_file(db: &Db, key: &str, path: &str) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM memory_files WHERE workspace=? AND path=?",
        params![key, path],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::memory::query::match_expr;
    use crate::memory::test_db;

    fn doc_of(source: Source, reference: &str, text: &str) -> Doc {
        Doc {
            source,
            reference: reference.to_owned(),
            text: text.to_owned(),
            tags: vec!["t".to_owned()],
            ts: 1.0,
        }
    }

    #[test]
    fn sync_inserts_updates_and_deletes_and_a_changed_text_loses_its_vector() {
        let (db, key) = test_db();
        let first = [
            doc_of(Source::Subject, "a#0", "alpha"),
            doc_of(Source::Subject, "b#0", "beta"),
        ];
        let count = sync(&db, &key, Source::Subject, "", &first).unwrap();
        assert_eq!(
            count,
            SyncCount {
                inserted: 2,
                updated: 0,
                deleted: 0
            }
        );
        for (id, text) in pending(&db, &key, "m", 10).unwrap() {
            assert!(set_embedding(&db, id, &text, "m", &[1.0, 0.0]).unwrap());
        }
        assert_eq!(pending_count(&db, &key, "m").unwrap(), 0);
        let mut retagged = doc_of(Source::Subject, "a#0", "alpha");
        retagged.tags = vec!["u".to_owned()];
        let second = [retagged, doc_of(Source::Subject, "c#0", "gamma")];
        let count = sync(&db, &key, Source::Subject, "", &second).unwrap();
        assert_eq!(
            count,
            SyncCount {
                inserted: 1,
                updated: 0,
                deleted: 1
            }
        );
        assert_eq!(
            pending(&db, &key, "m", 10).unwrap().len(),
            1,
            "only the new one"
        );
        let third = [
            doc_of(Source::Subject, "a#0", "alpha two"),
            doc_of(Source::Subject, "c#0", "gamma"),
        ];
        let count = sync(&db, &key, Source::Subject, "", &third).unwrap();
        assert_eq!(
            count,
            SyncCount {
                inserted: 0,
                updated: 1,
                deleted: 0
            }
        );
        let waiting: Vec<String> = pending(&db, &key, "m", 10)
            .unwrap()
            .into_iter()
            .map(|p| p.1)
            .collect();
        assert_eq!(waiting, vec!["alpha two", "gamma"]);
        // Another model's vectors are pending for this one.
        assert_eq!(pending_count(&db, &key, "other").unwrap(), 2);
    }

    #[test]
    fn a_prefix_scopes_a_sync_to_its_refs_and_other_sources_are_untouched() {
        let (db, key) = test_db();
        sync(
            &db,
            &key,
            Source::Retain,
            "x#",
            &[
                doc_of(Source::Retain, "x#0", "one"),
                doc_of(Source::Retain, "x#1", "two"),
            ],
        )
        .unwrap();
        sync(
            &db,
            &key,
            Source::Retain,
            "y#",
            &[doc_of(Source::Retain, "y#0", "three")],
        )
        .unwrap();
        sync(
            &db,
            &key,
            Source::Note,
            "",
            &[doc_of(Source::Note, "1#0", "four")],
        )
        .unwrap();
        let count = sync(
            &db,
            &key,
            Source::Retain,
            "x#",
            &[doc_of(Source::Retain, "x#0", "one again")],
        )
        .unwrap();
        assert_eq!(
            count,
            SyncCount {
                inserted: 0,
                updated: 1,
                deleted: 1
            }
        );
        let all: Vec<(&str, usize, usize)> = counts(&db, &key, None).unwrap();
        assert_eq!(all.iter().find(|c| c.0 == "retain").unwrap().1, 2);
        assert_eq!(all.iter().find(|c| c.0 == "note").unwrap().1, 1);
        // `%` and `_` in a prefix are literal.
        assert_eq!(
            sync(&db, &key, Source::Retain, "%", &[]).unwrap(),
            SyncCount::default()
        );
    }

    #[test]
    fn lexical_ranks_by_bm25_within_the_workspace_and_follows_updates() {
        let (db, key) = test_db();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/v', 1, 1)",
                [],
            )
            .unwrap();
        sync(
            &db,
            &key,
            Source::Note,
            "",
            &[
                doc_of(Source::Note, "1#0", "the merge guard refused the push"),
                doc_of(Source::Note, "2#0", "guard guard guard: the guard again"),
                doc_of(Source::Note, "3#0", "lunch at noon"),
            ],
        )
        .unwrap();
        sync(
            &db,
            "/v",
            Source::Note,
            "",
            &[doc_of(Source::Note, "1#0", "guard elsewhere")],
        )
        .unwrap();
        let expr = match_expr("guard").unwrap();
        let hits = lexical(&db, &key, &expr, 10).unwrap();
        let texts: Vec<String> = hits
            .iter()
            .map(|(id, _)| doc(&db, &key, *id).unwrap().unwrap().text)
            .collect();
        assert_eq!(
            texts,
            vec![
                "guard guard guard: the guard again",
                "the merge guard refused the push"
            ]
        );
        assert!(hits[0].1 < hits[1].1, "bm25 is lower for the better hit");
        sync(
            &db,
            &key,
            Source::Note,
            "",
            &[doc_of(Source::Note, "3#0", "lunch with the guard")],
        )
        .unwrap();
        let texts: Vec<String> = lexical(&db, &key, &expr, 10)
            .unwrap()
            .iter()
            .map(|(id, _)| doc(&db, &key, *id).unwrap().unwrap().text)
            .collect();
        assert_eq!(
            texts,
            vec!["lunch with the guard"],
            "the deleted and updated rows left the index"
        );
    }

    #[test]
    fn vectors_are_read_back_for_their_model_only_and_a_stale_text_is_not_overwritten() {
        let (db, key) = test_db();
        sync(
            &db,
            &key,
            Source::Retain,
            "",
            &[doc_of(Source::Retain, "P#0", "keep")],
        )
        .unwrap();
        let (id, _) = pending(&db, &key, "m", 1).unwrap()[0].clone();
        assert!(!set_embedding(&db, id, "an older text", "m", &[1.0]).unwrap());
        assert!(set_embedding(&db, id, "keep", "m", &[0.5, 0.5]).unwrap());
        assert_eq!(vectors(&db, &key, "m").unwrap(), vec![(id, vec![0.5, 0.5])]);
        assert_eq!(vectors(&db, &key, "n").unwrap().len(), 0);
        let shown = doc(&db, &key, id).unwrap().unwrap();
        assert_eq!(
            (shown.source.as_str(), shown.reference.as_str(), shown.tags),
            ("retain", "P#0", vec!["t".to_owned()])
        );
        assert_eq!(doc(&db, "/elsewhere", id).unwrap(), None);
    }

    #[test]
    fn a_transcript_cursor_is_kept_per_workspace_and_path() {
        let (db, key) = test_db();
        assert_eq!(file_seen(&db, &key, "/s/1.jsonl").unwrap(), None);
        set_file_seen(&db, &key, "/s/1.jsonl", 10, 2.5).unwrap();
        set_file_seen(&db, &key, "/s/1.jsonl", 20, 3.5).unwrap();
        assert_eq!(file_seen(&db, &key, "/s/1.jsonl").unwrap(), Some((20, 3.5)));
        assert_eq!(files(&db, &key).unwrap(), vec!["/s/1.jsonl"]);
        forget_file(&db, &key, "/s/1.jsonl").unwrap();
        assert_eq!(files(&db, &key).unwrap().len(), 0);
    }
}
