//! What the web's Memory page reads and deletes: the workspace's `memory_docs` listed newest first under a source and
//! time filter, a query answered by [`recall::search`] (the ranking `overlord memory search` shows, not a second one),
//! and the one deletion allowed, a retained row.

use std::fmt::Write as _;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{ToSql, params_from_iter};

use super::corpus::Source;
use super::recall::{CANDIDATES, Hit, Request, Search, search};
use super::store::{self, StoredDoc};

/// The most rows one page lists or one search shows.
pub const PAGE_MAX: usize = CANDIDATES;

/// Which docs a page shows: any of `sources` (all when empty), stamped within `since..=until` (epoch seconds).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Filter {
    pub sources: Vec<Source>,
    pub since: Option<f64>,
    pub until: Option<f64>,
}

impl Filter {
    fn admits(&self, doc: &StoredDoc) -> bool {
        (self.sources.is_empty() || self.sources.iter().any(|s| s.as_str() == doc.source))
            && self.since.is_none_or(|since| doc.ts >= since)
            && self.until.is_none_or(|until| doc.ts <= until)
    }
}

/// Why a doc of `source` cannot be deleted; none for a retained one. A ticket, note or transcript doc is derived
/// from its record: the next index pass would write it again, so it goes with its record, never on its own.
pub fn undeletable(source: &str) -> Option<&'static str> {
    match source {
        "retain" => None,
        "subject" | "note" => Some(
            "Indexed from a ticket or note: the next index pass would write it again. It goes when that record does.",
        ),
        _ => Some(
            "Indexed from a session transcript: the next index pass would write it again. It goes when the transcript does.",
        ),
    }
}

/// A page's rows, its match count before pagination, and the workspace's indexed row count.
#[derive(Debug)]
pub struct Page {
    pub rows: Vec<StoredDoc>,
    pub total: usize,
    pub docs: usize,
}

/// The workspace's docs matching `filter`, newest first: one page from `offset`, and how many match in all.
pub fn list(
    db: &Db,
    key: &str,
    filter: &Filter,
    limit: usize,
    offset: usize,
) -> Result<Page, Error> {
    let mut clause = String::from("workspace = ?");
    let mut args: Vec<Box<dyn ToSql>> = vec![Box::new(key.to_owned())];
    if !filter.sources.is_empty() {
        let marks = vec!["?"; filter.sources.len()].join(", ");
        let _ = write!(clause, " AND source IN ({marks})");
        for source in &filter.sources {
            args.push(Box::new(source.as_str().to_owned()));
        }
    }
    if let Some(since) = filter.since {
        clause.push_str(" AND ts >= ?");
        args.push(Box::new(since));
    }
    if let Some(until) = filter.until {
        clause.push_str(" AND ts <= ?");
        args.push(Box::new(until));
    }
    let (docs, total) = if args.len() == 1 {
        store::browse_doc_counts(db, key)?
    } else {
        let docs = store::indexed_doc_count(db, key)?;
        let total: i64 = db.conn().query_row(
            &format!("SELECT count(*) FROM memory_docs WHERE {clause}"),
            params_from_iter(args.iter().map(AsRef::as_ref)),
            |r| r.get(0),
        )?;
        (docs, usize::try_from(total).unwrap_or(0))
    };
    args.push(Box::new(i64::try_from(limit).unwrap_or(i64::MAX)));
    args.push(Box::new(i64::try_from(offset).unwrap_or(i64::MAX)));
    let mut stmt = db.conn().prepare(&format!(
        "SELECT id, source, ref, text, tags, ts FROM memory_docs
         WHERE {clause} ORDER BY ts DESC, id DESC LIMIT ? OFFSET ?"
    ))?;
    let rows = stmt
        .query_map(
            params_from_iter(args.iter().map(AsRef::as_ref)),
            store::decode_doc,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page { rows, total, docs })
}

/// `req`'s query through the recall every memory surface shares, reading its full candidate list, then keeping the
/// hits `filter` admits, best first, at most `limit` of them. The filter applies after the ranking so a hit's scores
/// are the ones `memory search` prints for it.
pub async fn find(
    db: Db,
    mut req: Request,
    filter: &Filter,
    limit: usize,
) -> Result<Search, Error> {
    req.limit = PAGE_MAX;
    let mut found = search(db, req).await?;
    found.hits.retain(|hit: &Hit| filter.admits(&hit.doc));
    found.hits.truncate(limit.min(PAGE_MAX));
    Ok(found)
}

/// Delete workspace `key`'s doc `id` (and, through the table's trigger, its index entry). Refused for a doc derived
/// from a record, not found for an id the workspace does not hold.
pub fn delete(db: &Db, key: &str, id: i64) -> Result<StoredDoc, Error> {
    let doc = store::doc(db, key, id)?
        .ok_or_else(|| Error::NotFound(format!("no memory row {id} in this workspace")))?;
    if let Some(why) = undeletable(&doc.source) {
        return Err(Error::refused(format!(
            "memory row {id} ({}) cannot be deleted: {why}",
            doc.source
        )));
    }
    db.conn().execute(
        "DELETE FROM memory_docs WHERE workspace=? AND id=?",
        rusqlite::params![key, id],
    )?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use std::sync::Arc;
    use std::time::Duration;

    use super::super::corpus::Doc;
    use super::super::embed::{Embedder, Reranker};
    use super::super::recall::tests_support::{Meaning, embed_text};
    use super::super::test_db;
    use super::*;

    fn put(db: &Db, key: &str, source: Source, reference: &str, text: &str, ts: f64) {
        let doc = Doc {
            source,
            reference: reference.to_owned(),
            text: text.to_owned(),
            tags: vec![],
            ts,
        };
        store::sync(db, key, source, reference, &[doc]).unwrap();
    }

    fn seeded() -> (Db, String) {
        let (db, key) = test_db();
        put(
            &db,
            &key,
            Source::Note,
            "1#0",
            "The car was parked outside",
            10.0,
        );
        put(
            &db,
            &key,
            Source::Retain,
            "mine#0",
            "A car is a vehicle",
            30.0,
        );
        put(&db, &key, Source::Subject, "s#0", "Lunch is at noon", 20.0);
        for (id, text) in store::pending(&db, &key, "fake", 10).unwrap() {
            store::set_embedding(&db, id, &text, "fake", &embed_text(&text)).unwrap();
        }
        (db, key)
    }

    fn request(key: &str, query: &str) -> Request {
        let embedder: Result<Arc<dyn Embedder>, String> = Ok(Arc::new(Meaning::instant()));
        let reranker: Result<Arc<dyn Reranker>, String> = Err("memory.rerank is off".to_owned());
        Request {
            key: key.to_owned(),
            query: query.to_owned(),
            limit: 10,
            embedder,
            reranker,
            deadline: Duration::from_secs(10),
        }
    }

    #[test]
    fn with_no_query_the_newest_rows_come_first_under_the_source_and_time_filter() {
        let (db, key) = seeded();
        let all = list(&db, &key, &Filter::default(), 10, 0).unwrap();
        assert_eq!((all.docs, all.total), (3, 3));
        assert_eq!(
            all.rows
                .iter()
                .map(|d| d.source.as_str())
                .collect::<Vec<_>>(),
            ["retain", "subject", "note"]
        );
        let only = Filter {
            sources: vec![Source::Note, Source::Retain],
            ..Filter::default()
        };
        let page = list(&db, &key, &only, 10, 0).unwrap();
        assert_eq!((page.rows.len(), page.total), (2, 2));
        let window = Filter {
            since: Some(15.0),
            until: Some(25.0),
            ..Filter::default()
        };
        let page = list(&db, &key, &window, 10, 0).unwrap();
        assert_eq!(page.rows[0].source, "subject");
        assert_eq!(page.rows.len(), 1);
        let page = list(&db, &key, &Filter::default(), 1, 1).unwrap();
        assert_eq!((page.rows[0].source.as_str(), page.total), ("subject", 3));
    }

    #[test]
    fn a_filtered_page_returns_complete_rows_in_descending_id_order_when_times_tie() {
        let (db, key) = seeded();
        for reference in ["2#0", "3#0", "4#0"] {
            let doc = Doc {
                source: Source::Note,
                reference: reference.to_owned(),
                text: format!("A note for {reference}"),
                tags: vec!["subject:my-ticket".to_owned(), "session:Ann".to_owned()],
                ts: 20.0,
            };
            store::sync(&db, &key, doc.source, reference, &[doc]).unwrap();
        }
        let filter = Filter {
            sources: vec![Source::Note],
            since: Some(20.0),
            until: Some(20.0),
        };
        let page = list(&db, &key, &filter, 2, 1).unwrap();
        assert_eq!(page.total, 3);
        assert!(page.rows[0].id > page.rows[1].id);
        assert_eq!(
            page.rows
                .iter()
                .map(|d| (d.reference.as_str(), d.text.as_str(), d.ts))
                .collect::<Vec<_>>(),
            [
                ("3#0", "A note for 3#0", 20.0),
                ("2#0", "A note for 2#0", 20.0)
            ]
        );
        for doc in page.rows {
            assert_eq!(doc.source, "note");
            assert_eq!(doc.tags, ["subject:my-ticket", "session:Ann"]);
        }
        let empty = list(&db, &key, &filter, 2, 3).unwrap();
        assert_eq!(empty.rows.first().map(|row| row.id), None);
        assert_eq!(empty.total, 3);
    }

    #[tokio::test]
    async fn a_query_runs_the_shared_recall_and_the_filter_keeps_its_scores() {
        let (db, key) = seeded();
        let ranked = search(db, request(&key, "car")).await.unwrap();
        let (db, key) = seeded();
        let filtered = find(
            db,
            request(&key, "car"),
            &Filter {
                sources: vec![Source::Retain],
                ..Filter::default()
            },
            10,
        )
        .await
        .unwrap();
        assert_eq!(filtered.hits.len(), 1);
        let kept = &filtered.hits[0];
        assert_eq!(kept.doc.source, "retain");
        let same = ranked
            .hits
            .iter()
            .find(|h| h.doc.source == "retain")
            .unwrap();
        assert_eq!(
            (kept.lexical, kept.vector, kept.score),
            (same.lexical, same.vector, same.score)
        );
        assert_eq!(filtered.vector, super::super::recall::Stage::Used);
    }

    #[test]
    fn only_a_retained_row_is_deleted_and_a_derived_one_is_refused_with_its_reason() {
        let (db, key) = seeded();
        let rows = list(&db, &key, &Filter::default(), 10, 0).unwrap().rows;
        for row in rows.iter().filter(|d| d.source != "retain") {
            let refused = delete(&db, &key, row.id).unwrap_err();
            assert!(
                refused.message().contains("would write it again"),
                "{}",
                refused.message()
            );
            assert!(store::doc(&db, &key, row.id).unwrap().is_some());
        }
        let retained = rows.iter().find(|d| d.source == "retain").unwrap();
        delete(&db, &key, retained.id).unwrap();
        assert!(store::doc(&db, &key, retained.id).unwrap().is_none());
        let gone = store::lexical(&db, &key, "\"vehicle\"", 5).unwrap();
        assert!(gone.is_empty(), "its index entry went with it");
        assert!(matches!(
            delete(&db, &key, retained.id),
            Err(Error::NotFound(_))
        ));
    }
}
