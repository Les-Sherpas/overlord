//! Keeping the local memory's index caught up with the workspace's records: [`index`] makes `memory_docs` the current
//! tickets, notes and Keep in mind pins (and the session transcripts, behind `memory.sessions`), then embeds every doc
//! that has no vector by the embedder's model yet. It runs from `overlord memory init`, as the `memory.index` job a
//! closed ticket queues, and never fails a close: a missing embedder only leaves docs for keyword search.

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use overlord_core::Error;
use overlord_core::state::StateDir;
use overlord_db::Db;
use serde_json::{Value, json};

use super::corpus::{Doc, Source, record_docs, session_docs, session_files, session_prefix};
use super::embed::{Embedder, Reranker};
use super::store::{self, SyncCount};
use crate::config::stored::MEMORY_SESSIONS;
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::store::stored::stored_choice;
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

/// Make the tickets', notes' and Keep in mind pins' docs the workspace's current ones: a few thousand rows at most, so a
/// dispatch refreshes them before it recalls.
pub fn sync_records(db: &Db, key: &str) -> Result<SyncCount, Error> {
    let records = record_docs(db, key)?;
    let mut count = SyncCount::default();
    for source in [Source::Subject, Source::Note, Source::Pin] {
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
    let mut read = 0;
    let wanted = if sessions {
        session_files(db, key)?
    } else {
        Vec::new()
    };
    let wanted_names: Vec<String> = wanted
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    for path in &wanted {
        let name = path.to_string_lossy().into_owned();
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
        let mtime = mtime_of(&meta);
        let seen = store::file_seen(db, key, &name)?;
        if seen == Some((size, mtime)) {
            continue;
        }
        count.add(store::sync(
            db,
            key,
            Source::Session,
            &session_prefix(path),
            &session_docs(path),
        )?);
        store::set_file_seen(db, key, &name, size, mtime)?;
        read += 1;
    }
    for gone in store::files(db, key)?
        .into_iter()
        .filter(|f| !wanted_names.contains(f))
    {
        count.add(store::sync(
            db,
            key,
            Source::Session,
            &session_prefix(Path::new(&gone)),
            &[],
        )?);
        store::forget_file(db, key, &gone)?;
    }
    if !sessions {
        count.add(store::sync(db, key, Source::Session, "", &[])?);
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
    let sessions = stored_choice(&db, key, MEMORY_SESSIONS, &["on", "off"], "off")? == "on";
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
        assert_eq!(store::counts(&db, &key, None).unwrap()[3].1, 3);
    }
}
