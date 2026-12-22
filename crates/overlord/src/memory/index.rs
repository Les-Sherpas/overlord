//! Keeping the local memory's index caught up with the workspace's records: [`index`] makes `memory_docs` the current
//! tickets and notes (and the session transcripts, behind `memory.sessions`), then embeds every doc
//! that has no vector by the embedder's model yet. It runs from `overlord memory init`, as the `memory.index` job a
//! closed ticket queues, and never fails a close: a missing embedder only leaves docs for keyword search.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use overlord_core::Error;
use overlord_core::state::StateDir;
use overlord_db::Db;
use serde_json::{Value, json};

use super::corpus::{Doc, Source, record_docs, session_docs, session_files};
use super::embed::{Embedder, Reranker};
use super::store::{self, SyncCount};
use crate::config::stored::{MEMORY_SESSIONS, stored_value};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use overlord_core::Env;

/// Docs embedded per model call.
pub const BATCH: usize = 32;
/// The most session-transcript docs a workspace's corpus holds. The daily retention pass
/// ([`crate::memory::store::prune`]) trims to it, newest kept: the index takes in every transcript that changed, so
/// a session that just ran is always in the corpus, and the pass is what bounds it.
pub const SESSION_DOCS_MAX: usize = 20_000;

/// What one [`index`] pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub synced: SyncCount,
    pub transcripts: usize,
    pub embedded: usize,
    /// Docs still without a vector: all of them when `skipped` says why nothing was embedded.
    pub remaining: usize,
    pub skipped: Option<String>,
    /// Why the rerank model was not made ready; none when it was.
    pub rerank_skipped: Option<String>,
}

impl Report {
    pub fn json(&self) -> Value {
        json!({
            "docs": {"inserted": self.synced.inserted, "updated": self.synced.updated, "deleted": self.synced.deleted},
            "transcripts": self.transcripts,
            "embedded": self.embedded,
            "not_embedded": self.remaining,
            "embeddings": self.skipped.as_ref().map_or_else(|| "used".to_owned(), |why| format!("skipped: {why}")),
            "rerank": self.rerank_skipped.as_ref().map_or_else(|| "ready".to_owned(), |why| format!("skipped: {why}")),
        })
    }
}

/// The state dir's db, as every overlordd handle is opened.
pub fn open_db(env: &Env) -> Result<Db, Error> {
    let dir = StateDir::resolve(env)?;
    Db::open(&overlord_db::path_in(dir.path()), env)
}

fn mtime_of(meta: &std::fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Make the tickets' and notes' docs the workspace's current ones: a few thousand rows at most, so a
/// dispatch refreshes them before it recalls.
pub fn sync_records(db: &Db, key: &str) -> Result<SyncCount, Error> {
    let records = record_docs(db, key)?;
    let mut count = SyncCount::default();
    for source in [Source::Subject, Source::Note] {
        let docs: Vec<Doc> = records
            .iter()
            .filter(|d| d.source == source)
            .cloned()
            .collect();
        count.add(store::sync(db, key, source, "", &docs)?);
    }
    Ok(count)
}

/// Make `memory_docs` the workspace's current records: the three record sources whole, and the transcripts of its
/// sessions whose size or mtime moved since they were read (`sessions` off: no transcript doc stays). The corpus is
/// bounded afterwards, by the cap the retention pass enforces ([`SESSION_DOCS_MAX`]); the index itself never refuses a
/// transcript, or the newest sessions would never enter the corpus.
pub fn sync_corpus(db: &Db, key: &str, sessions: bool) -> Result<(SyncCount, usize), Error> {
    let mut count = sync_records(db, key)?;
    if !sessions {
        count.add(store::clear_files(db, key)?);
        return Ok((count, 0));
    }
    let mut read = 0;
    let mut unvisited = store::files(db, key)?;
    for file in session_files(db, key)? {
        let seen = unvisited.remove(&file);
        let path = Path::new(&file);
        let meta = match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            Err(error)
                if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                tracing::debug!(%error, "memory: transcript metadata unavailable");
                continue;
            }
            _ => {
                if seen.is_some() {
                    count.add(store::forget_file(db, key, &file)?);
                }
                continue;
            }
        };
        let stamp = (
            i64::try_from(meta.len()).unwrap_or(i64::MAX),
            mtime_of(&meta),
        );
        if seen.flatten() == Some(stamp) {
            continue;
        }
        let docs = match session_docs(path) {
            Ok(docs) => docs,
            Err(error) => {
                tracing::debug!(%error, "memory: transcript read failed");
                continue;
            }
        };
        count.add(store::sync_file(db, key, &file, stamp, docs)?);
        read += 1;
    }
    for gone in unvisited.keys() {
        count.add(store::forget_file(db, key, gone)?);
    }
    Ok((count, read))
}

/// One pass: [`sync_corpus`], then embed what has no vector by `embedder`'s model, [`BATCH`] at a time, until none is
/// left or a call fails (the docs wait for the next pass).
pub async fn index(
    mut db: Db,
    key: &str,
    embedder: Result<Arc<dyn Embedder>, String>,
    reranker: Result<Arc<dyn Reranker>, String>,
) -> Result<Report, Error> {
    let sessions = stored_value(&db, key, MEMORY_SESSIONS)? == "on";
    let (synced, transcripts) = sync_corpus(&db, key, sessions)?;
    let (done, waiting, stopped) = embed_pending(&mut db, key, embedder).await?;
    let rerank_skipped = match reranker {
        Err(why) => Some(why),
        Ok(reranker) => reranker
            .prepare()
            .await
            .err()
            .map(|e| e.message().to_owned()),
    };
    Ok(Report {
        synced,
        transcripts,
        embedded: done,
        remaining: waiting,
        skipped: stopped,
        rerank_skipped,
    })
}

/// Embed every doc that has no vector by `embedder`'s model, [`BATCH`] at a time, until none is left or a call fails
/// (the docs wait for the next pass): how many were embedded, how many still wait, and why embedding stopped. The db
/// is `&mut` only so the future is `Send` (`&Db` is not, a SQLite connection being `Send` but not `Sync`).
pub async fn embed_pending(
    db: &mut Db,
    key: &str,
    chosen: Result<Arc<dyn Embedder>, String>,
) -> Result<(usize, usize, Option<String>), Error> {
    let model_seam = match chosen {
        Err(why) => return Ok((0, store::pending_count(db, key, "")?, Some(why))),
        Ok(seam) => seam,
    };
    let model = model_seam.model().to_owned();
    let mut done = 0;
    let mut stopped = None;
    loop {
        let batch = store::pending(db, key, &model, BATCH)?;
        if batch.is_empty() {
            break;
        }
        let texts: Vec<String> = batch.iter().map(|(_, t)| t.clone()).collect();
        match model_seam.embed(texts, false).await {
            Ok(vectors) if vectors.len() == batch.len() => {
                for ((id, text), vector) in batch.iter().zip(&vectors) {
                    if store::set_embedding(db, *id, text, &model, vector)? {
                        done += 1;
                    }
                }
            }
            Ok(_) => {
                stopped = Some("the embedder answered a wrong number of vectors".to_owned());
                break;
            }
            Err(e) => {
                stopped = Some(e.message().to_owned());
                break;
            }
        }
    }
    Ok((done, store::pending_count(db, key, &model)?, stopped))
}

/// `memory.index`: payload `{key}`; does nothing while the backend is not `local` (a ticket closed meanwhile, or a
/// switch since it was queued). The pass's report is the job's result.
pub async fn memory_index(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let Some(key) = p.get("key").and_then(Value::as_str) else {
        return Err(Error::internal("memory.index: payload needs a key"));
    };
    let db = open_db(&deps.env)?;
    if super::backend(&db, key)? != super::Backend::Local {
        return Ok(json!({"skipped": "memory.backend is not local"}));
    }
    let embedder = super::embed::embedder_for(&deps.env, &db, key);
    let reranker = super::embed::reranker_for(&deps.env, &db, key);
    Ok(index(db, key, embedder, reranker).await?.json())
}

/// The job table this domain adds (`memory.index`).
pub fn memory_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("memory.index", handler(memory_index))]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::memory::recall::tests_support::Meaning;
    use crate::memory::test_db;

    fn seed(db: &Db) {
        db.conn()
            .execute_batch(
                "INSERT INTO subjects (workspace, slug, title, body, created_ts) VALUES ('/w', 'fix-a', 'Fix A', 'The car brief.', 5);
                 INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/w', 'fix-a', 'Ann', 'Lunch decided.', 6);",
            )
            .unwrap();
    }

    #[tokio::test]
    async fn a_pass_syncs_the_records_and_embeds_every_doc_once() {
        let (db, key) = test_db();
        seed(&db);
        let embedder: Arc<dyn Embedder> = Arc::new(Meaning::instant());
        let first = index(db, &key, Ok(Arc::clone(&embedder)), Err("off".to_owned()))
            .await
            .unwrap();
        assert_eq!(first.synced.inserted, 2);
        assert_eq!(
            (first.embedded, first.remaining, first.skipped),
            (2, 0, None)
        );
        let (db, key) = test_db();
        seed(&db);
        let again = index(db, &key, Ok(embedder), Err("off".to_owned()))
            .await
            .unwrap();
        assert_eq!(again.embedded, 2);
    }

    #[tokio::test]
    async fn without_an_embedder_the_docs_are_indexed_for_keywords_and_wait() {
        let (db, key) = test_db();
        seed(&db);
        let report = index(db, &key, Err("no model".to_owned()), Err("off".to_owned()))
            .await
            .unwrap();
        assert_eq!(
            (report.synced.inserted, report.embedded, report.remaining),
            (2, 0, 2)
        );
        assert_eq!(report.json()["embeddings"], "skipped: no model");
    }

    #[test]
    fn transcripts_are_indexed_when_changed_and_dropped_when_the_setting_goes_off() {
        let (db, key) = test_db();
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("1_u.jsonl");
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, session_file, created_ts) VALUES ('/w', 'Ann', 'worker', ?, 1)",
                [file.to_string_lossy()],
            )
            .unwrap();
        let long = "y".repeat(100);
        let message = |role: &str| {
            format!(
                r#"{{"type":"message","message":{{"role":"{role}","content":[{{"type":"text","text":"{long}"}}]}}}}"#
            )
        };
        std::fs::write(&file, message("user")).unwrap();
        let (count, read) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!((count.inserted, read), (1, 1));
        let (count, read) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!(
            (count, read),
            (SyncCount::default(), 0),
            "an unchanged file is not read again"
        );
        std::fs::write(
            &file,
            format!("{}\n{}", message("user"), message("assistant")),
        )
        .unwrap();
        let (count, read) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!(
            (count.inserted, read),
            (1, 1),
            "a grown file is read again, its old docs kept"
        );
        let (count, _) = sync_corpus(&db, &key, false).unwrap();
        assert_eq!(count.deleted, 2);
        assert_eq!(store::files(&db, &key).unwrap().len(), 0);
    }

    fn register_transcript(db: &Db, key: &str, name: &str, path: &Path) {
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, session_file, created_ts)
                 VALUES (?, ?, 'worker', ?, 1)",
                rusqlite::params![key, name, path.to_str().unwrap()],
            )
            .unwrap();
    }

    fn message(body: &str) -> String {
        json!({"type": "message", "message": {"role": "user", "content": body}}).to_string()
    }

    fn write_at(path: &Path, bytes: &[u8], seconds: u64) {
        use std::fs::{File, FileTimes};
        use std::io::Write as _;
        use std::time::Duration;

        let mut file = File::create(path).unwrap();
        file.write_all(bytes).unwrap();
        file.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(seconds)))
            .unwrap();
    }

    #[test]
    fn an_unreadable_transcript_keeps_its_rows_and_cursor_until_readable_even_at_the_same_stamp() {
        let (db, key) = test_db();
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("chat.jsonl");
        let path = file.to_str().unwrap();
        register_transcript(&db, &key, "Ann", &file);
        let old = message(&"saffron ".repeat(20));
        let new = message(&"paprika ".repeat(20));
        write_at(&file, old.as_bytes(), 100);
        assert_eq!(sync_corpus(&db, &key, true).unwrap().1, 1);
        let hits = store::lexical(&db, &key, "\"saffron\"", 10).unwrap();
        assert_eq!(hits.len(), 1);
        let id = hits[0].0;
        let previous = store::doc(&db, &key, id).unwrap();
        let cursor = store::files(&db, &key).unwrap();
        let mut bad = new.as_bytes().to_vec();
        bad[0] = 0xff;
        write_at(&file, &bad, 200);
        let meta = std::fs::metadata(&file).unwrap();
        let failed_stamp = (meta.len(), meta.modified().unwrap());
        assert_eq!(
            sync_corpus(&db, &key, true).unwrap(),
            (SyncCount::default(), 0)
        );
        assert_eq!(store::doc(&db, &key, id).unwrap(), previous);
        assert_eq!(store::files(&db, &key).unwrap(), cursor);

        write_at(&file, new.as_bytes(), 200);
        let meta = std::fs::metadata(&file).unwrap();
        assert_eq!((meta.len(), meta.modified().unwrap()), failed_stamp);
        let (count, reads) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!((count.updated, reads), (1, 1));
        assert_eq!(
            store::lexical(&db, &key, "\"saffron\"", 10).unwrap(),
            Vec::<(i64, f64)>::new()
        );
        assert_eq!(
            store::lexical(&db, &key, "\"paprika\"", 10).unwrap()[0].0,
            id
        );

        write_at(&file, b"", 300);
        let (count, reads) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!((count.deleted, reads), (1, 1));
        assert_eq!(store::doc(&db, &key, id).unwrap(), None);
        assert_ne!(store::files(&db, &key).unwrap().get(path), cursor.get(path));
        assert_eq!(
            sync_corpus(&db, &key, true).unwrap(),
            (SyncCount::default(), 0)
        );
    }

    #[test]
    fn ambiguous_legacy_chunks_survive_until_the_last_candidate_transcript_is_read() {
        let (db, key) = test_db();
        let root = tempfile::tempdir().unwrap();
        let name = "chat%_.jsonl";
        let paths = ["first", "second"].map(|dir| {
            let folder = root.path().join(dir);
            std::fs::create_dir(&folder).unwrap();
            let path = folder.join(name);
            register_transcript(&db, &key, dir, &path);
            db.conn()
                .execute(
                    "INSERT INTO memory_files (workspace, path, size, mtime, legacy_name)
                     VALUES (?, ?, 1, 100, ?)",
                    rusqlite::params![key, path.to_str().unwrap(), name],
                )
                .unwrap();
            path
        });
        db.conn()
            .execute(
                "INSERT INTO memory_docs (workspace, source, ref, text, ts)
                 VALUES (?, 'session', 'chat%_.jsonl:1#0', 'old chamomile', 1)",
                [&key],
            )
            .unwrap();
        write_at(
            &paths[0],
            message(&"lemongrass ".repeat(12)).as_bytes(),
            100,
        );
        write_at(&paths[1], &[0xff], 100);
        let (count, reads) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!((count.inserted, count.deleted, reads), (1, 0, 1));
        assert_eq!(
            store::lexical(&db, &key, "\"chamomile\"", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store::files(&db, &key)
                .unwrap()
                .get(paths[1].to_str().unwrap()),
            Some(&None)
        );

        write_at(&paths[1], message(&"spearmint ".repeat(12)).as_bytes(), 100);
        let (count, reads) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!((count.inserted, count.deleted, reads), (1, 1, 1));
        assert_eq!(
            store::lexical(&db, &key, "\"chamomile\"", 10).unwrap(),
            Vec::<(i64, f64)>::new()
        );
        assert_eq!(
            store::lexical(&db, &key, "\"lemongrass\" OR \"spearmint\"", 10)
                .unwrap()
                .len(),
            2
        );
    }

    /// Every session that recorded a transcript is in the corpus: the index never refuses one on a count, or a long
    /// lived workspace's newest conversations would never be searchable. The bound is the retention pass's
    /// ([`store::prune`]), which trims to the newest [`SESSION_DOCS_MAX`] afterwards.
    #[test]
    fn every_sessions_transcript_is_indexed_and_one_sessions_outlives_the_other() {
        let (db, key) = test_db();
        let root = tempfile::tempdir().unwrap();
        let long = "z".repeat(100);
        let message = format!(
            r#"{{"type":"message","message":{{"role":"user","content":[{{"type":"text","text":"{long}"}}]}}}}"#
        );
        let session = |name: &str| {
            let file = root.path().join(format!("{name}.jsonl"));
            db.conn()
                .execute(
                    "INSERT INTO sessions (workspace, name, profile, session_file, created_ts) VALUES ('/w', ?, 'worker', ?, 1)",
                    rusqlite::params![name, file.to_string_lossy()],
                )
                .unwrap();
            file
        };
        let first = session("a");
        std::fs::write(&first, &message).unwrap();
        assert_eq!(sync_corpus(&db, &key, true).unwrap().1, 1);
        let second = session("b");
        std::fs::write(&second, &message).unwrap();
        std::fs::write(&first, format!("{message}\n{message}")).unwrap();
        let (count, read) = sync_corpus(&db, &key, true).unwrap();
        assert_eq!(
            (count.inserted, read),
            (2, 2),
            "the grown transcript and the new one are both read"
        );
        assert_eq!(store::files(&db, &key).unwrap().len(), 2);
        assert_eq!(
            store::counts(&db, &key, None).unwrap()[2],
            ("session", 3, 0)
        );
    }
}
