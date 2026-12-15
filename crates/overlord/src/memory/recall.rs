//! A recall on the local memory: the keyword ranking (FTS5 `bm25()`) and the meaning ranking (cosine over the stored
//! vectors, brute force) fused by Reciprocal Rank Fusion, the best of them reordered by a cross-encoder when one is
//! available. Every stage that cannot run says why ([`Stage::Skipped`]) and the stages before it still answer: no
//! model, no vectors, a deadline passed or a failing model leave the keyword ranking, never an error. The caller's
//! deadline bounds the whole recall; the embedding and the rerank get what time is left.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde_json::{Map, Value, json};
use tokio::time::{Instant, timeout};

use super::embed::{Embedder, Reranker};
use super::query::{RRF_K, dot, match_expr, rrf};
use super::store::{self, StoredDoc};

/// How many hits each ranking contributes to the fusion.
pub const CANDIDATES: usize = 50;
/// The least cosine a hit needs to enter the meaning ranking: RRF has no absolute scale, so without a floor every
/// query would fill the ranking with its least-unrelated documents.
pub const MIN_COSINE: f32 = 0.5;
/// How many fused hits the cross-encoder reads.
pub const RERANK_TOP: usize = 20;

/// Whether a stage of a recall ran, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Used,
    Skipped(String),
}

impl Stage {
    fn json(&self) -> Value {
        match self {
            Stage::Used => json!("used"),
            Stage::Skipped(why) => json!(format!("skipped: {why}")),
        }
    }
}

/// One hit and every score that put it where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub doc: StoredDoc,
    /// Rank (from 1) and BM25 score (higher is better) in the keyword ranking, when the hit is in it.
    pub lexical: Option<(usize, f64)>,
    /// Rank (from 1) and cosine in the meaning ranking, when the hit is in it.
    pub vector: Option<(usize, f32)>,
    /// The keyword and meaning rankings fused.
    pub rrf: f64,
    /// The cross-encoder's score, when it read this hit.
    pub rerank: Option<f32>,
    /// What the hit is ordered by: `rrf`, plus the cross-encoder's ranking fused in the same way when it ran.
    pub score: f64,
}

/// A recall's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    pub query: String,
    /// The FTS5 query the words became; none when no word was searchable.
    pub lexical_query: Option<String>,
    pub vector: Stage,
    pub rerank: Stage,
    pub docs: usize,
    pub embedded: usize,
    pub hits: Vec<Hit>,
}

/// What a recall is asked and with what.
#[derive(Debug)]
pub struct Request {
    pub key: String,
    pub query: String,
    pub limit: usize,
    pub embedder: Result<Arc<dyn Embedder>, String>,
    pub reranker: Result<Arc<dyn Reranker>, String>,
    /// The time the whole recall may take.
    pub deadline: Duration,
}

fn skipped(why: impl Into<String>) -> Stage {
    Stage::Skipped(why.into())
}

/// The recall. The db is owned so the future holds no borrow across an await.
pub async fn search(db: Db, req: Request) -> Result<Search, Error> {
    let started = Instant::now();
    let left = || req.deadline.saturating_sub(started.elapsed());
    let expr = match_expr(&req.query);
    let lexical: Vec<(i64, f64)> = match &expr {
        Some(expr) => store::lexical(&db, &req.key, expr, CANDIDATES)?,
        None => Vec::new(),
    };
    let counts = store::counts(&db, &req.key, req.embedder.as_ref().ok().map(|e| e.model()))?;
    let docs = counts.iter().map(|c| c.1).sum();
    let with_vectors = counts.iter().map(|c| c.2).sum();

    let (vector_stage, vector_ranking) = match &req.embedder {
        Err(why) => (skipped(why.clone()), Vec::new()),
        Ok(embedder) => {
            let stored = store::vectors(&db, &req.key, embedder.model())?;
            rank_by_meaning(embedder.as_ref(), &stored, &req, left).await
        }
    };
    let keep = req.limit.max(RERANK_TOP);
    let mut hits = fuse_hits(&db, &req.key, &lexical, &vector_ranking, keep)?;
    drop(db);

    let rerank_stage = rerank(&mut hits, &req, left).await;
    hits.truncate(req.limit);
    Ok(Search {
        query: req.query,
        lexical_query: expr,
        vector: vector_stage,
        rerank: rerank_stage,
        docs,
        embedded: with_vectors,
        hits,
    })
}

/// The meaning ranking: the `stored` vectors at [`MIN_COSINE`] or more from the query's, best first, at most
/// [`CANDIDATES`]; the embedding gets what is `left` of the deadline.
async fn rank_by_meaning(
    embedder: &dyn Embedder,
    stored: &[(i64, Vec<f32>)],
    req: &Request,
    left: impl Fn() -> Duration,
) -> (Stage, Vec<(i64, f32)>) {
    if stored.is_empty() {
        return (
            skipped("no document is embedded yet (`overlord memory init` embeds them)"),
            Vec::new(),
        );
    }
    let vectors = match timeout(left(), embedder.embed(vec![req.query.clone()], true)).await {
        Err(_) => {
            let why = format!(
                "the query's embedding passed the {:?} deadline",
                req.deadline
            );
            return (skipped(why), Vec::new());
        }
        Ok(Err(e)) => return (skipped(e.message().to_owned()), Vec::new()),
        Ok(Ok(vectors)) => vectors,
    };
    let Some(query) = vectors.first() else {
        return (skipped("the embedder answered no vector"), Vec::new());
    };
    let mut by_cosine: Vec<(i64, f32)> = stored
        .iter()
        .filter(|(_, v)| v.len() == query.len())
        .map(|(id, v)| (*id, dot(query, v)))
        .filter(|(_, cosine)| *cosine >= MIN_COSINE)
        .collect();
    by_cosine.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    by_cosine.truncate(CANDIDATES);
    (Stage::Used, by_cosine)
}

/// The keyword and meaning rankings fused by RRF, one hit per record (its best-ranked chunk), at most `keep`.
fn fuse_hits(
    db: &Db,
    key: &str,
    lexical: &[(i64, f64)],
    vector: &[(i64, f32)],
    keep: usize,
) -> Result<Vec<Hit>, Error> {
    let lexical_ids: Vec<i64> = lexical.iter().map(|(id, _)| *id).collect();
    let vector_ids: Vec<i64> = vector.iter().map(|(id, _)| *id).collect();
    let mut hits: Vec<Hit> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (id, fused) in rrf(&lexical_ids, &vector_ids) {
        if hits.len() == keep {
            break;
        }
        let Some(doc) = store::doc(db, key, id)? else {
            continue;
        };
        // One hit per record: its best-ranked chunk stands for it, so a long brief does not crowd out the rest.
        if !seen.insert(document_id(&doc)) {
            continue;
        }
        hits.push(Hit {
            doc,
            lexical: lexical_ids
                .iter()
                .position(|x| *x == id)
                .and_then(|at| lexical.get(at).map(|(_, bm25)| (at + 1, -*bm25))),
            vector: vector_ids
                .iter()
                .position(|x| *x == id)
                .and_then(|at| vector.get(at).map(|(_, cos)| (at + 1, *cos))),
            rrf: fused,
            rerank: None,
            score: fused,
        });
    }
    Ok(hits)
}

/// The cross-encoder's reading of the best [`RERANK_TOP`] hits, fused into their scores and the hits reordered by
/// them; it gets what is `left` of the deadline.
async fn rerank(hits: &mut [Hit], req: &Request, left: impl Fn() -> Duration) -> Stage {
    let reranker = match &req.reranker {
        Err(why) => return skipped(why.clone()),
        Ok(_) if hits.len() < 2 => return skipped("fewer than two hits to order"),
        Ok(reranker) => reranker,
    };
    let reading = hits.len().min(RERANK_TOP);
    let texts: Vec<String> = hits
        .iter()
        .take(reading)
        .map(|h| h.doc.text.clone())
        .collect();
    let scores = match timeout(left(), reranker.rerank(req.query.clone(), texts)).await {
        Err(_) => return skipped(format!("the rerank passed the {:?} deadline", req.deadline)),
        Ok(Err(e)) => return skipped(e.message().to_owned()),
        Ok(Ok(scores)) if scores.len() != reading => {
            return skipped("the reranker answered a wrong number of scores");
        }
        Ok(Ok(scores)) => scores,
    };
    for (hit, score) in hits.iter_mut().zip(scores) {
        hit.rerank = Some(score);
    }
    // The cross-encoder's order is a third ranking fused like the other two: it lifts what it prefers, but cannot bury
    // a hit both other rankings put first on a near-tie of its own.
    let mut by_rerank: Vec<usize> = (0..reading).collect();
    by_rerank.sort_by(|a, b| {
        let score = |i: &usize| hits.get(*i).and_then(|h| h.rerank).unwrap_or(f32::MIN);
        score(b).total_cmp(&score(a))
    });
    for (rank, at) in (1_u32..).zip(by_rerank) {
        if let Some(hit) = hits.get_mut(at) {
            hit.score = hit.rrf + 1.0 / (RRF_K + f64::from(rank));
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    Stage::Used
}

/// How deep in each ranking a dispatch's fact must sit.
pub const AGREE_RANK: usize = 10;

/// The hits a dispatch's brief carries: those both rankings put in their top [`AGREE_RANK`] (the keyword ranking's
/// alone when the vectors did not run), less the dispatched ticket's own brief. A dispatch's query is its ticket's
/// title and brief, long enough for either ranking alone to rank something first whatever it asks: their agreement is
/// what says a record is about the ticket. The query's first line is the ticket's title; a ticket's own chunks open
/// with `[<slug>] <title>`.
pub fn dispatch_facts(search: &Search) -> Vec<&Hit> {
    let title = search.query.lines().next().unwrap_or_default().trim();
    let own_head = format!("] {title}");
    let within = |rank: Option<usize>| rank.is_some_and(|r| r <= AGREE_RANK);
    search
        .hits
        .iter()
        .filter(|h| within(h.lexical.map(|l| l.0)))
        .filter(|h| search.vector != Stage::Used || within(h.vector.map(|v| v.0)))
        .filter(|h| {
            title.is_empty()
                || h.doc.source != "subject"
                || !h
                    .doc
                    .text
                    .lines()
                    .next()
                    .is_some_and(|head| head.ends_with(&own_head))
        })
        .collect()
}

/// A doc's id as a recall prints it: its source and its record, without the chunk number.
pub fn document_id(doc: &StoredDoc) -> String {
    let record = doc
        .reference
        .rsplit_once('#')
        .map_or(doc.reference.as_str(), |(record, _)| record);
    format!("{}/{record}", doc.source)
}

/// The hits in the shape `memory recall` prints (`hindsight::bank::recall_fields`' input), so callers do not change.
pub fn recall_rows(search: &Search) -> Vec<Map<String, Value>> {
    search
        .hits
        .iter()
        .map(|hit| {
            let mut row = Map::new();
            row.insert("text".to_owned(), Value::from(hit.doc.text.clone()));
            row.insert("type".to_owned(), Value::from(hit.doc.source.clone()));
            row.insert("tags".to_owned(), json!(hit.doc.tags));
            if let Some(at) = iso(Some(hit.doc.ts)) {
                row.insert("occurred_start".to_owned(), Value::from(at));
            }
            row.insert("document_id".to_owned(), Value::from(document_id(&hit.doc)));
            row
        })
        .collect()
}

/// `memory search`'s answer: the query as the keyword side read it, what each stage did, and every hit with the scores
/// that ranked it (keyword rank and BM25, meaning rank and cosine, the fused score, the cross-encoder's score).
pub fn explain(search: &Search) -> Value {
    let hits: Vec<Value> = search
        .hits
        .iter()
        .enumerate()
        .map(|(at, hit)| {
            json!({
                "rank": at + 1,
                "document_id": document_id(&hit.doc),
                "source": hit.doc.source,
                "text": excerpt(&hit.doc.text),
                "lexical": hit.lexical.map(|(rank, bm25)| json!({"rank": rank, "bm25": round(bm25)})),
                "vector": hit.vector.map(|(rank, cosine)| json!({"rank": rank, "cosine": round(f64::from(cosine))})),
                "rrf": round(hit.rrf),
                "rerank": hit.rerank.map(|s| round(f64::from(s))),
                "score": round(hit.score),
            })
        })
        .collect();
    json!({
        "query": search.query,
        "lexical_query": search.lexical_query,
        "vector": search.vector.json(),
        "rerank": search.rerank.json(),
        "docs": search.docs,
        "embedded": search.embedded,
        "hits": hits,
    })
}

fn round(x: f64) -> f64 {
    (x * 1_000_000.0).round() / 1_000_000.0
}

fn excerpt(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 160 {
        return flat;
    }
    let cut: String = flat.chars().take(160).collect();
    format!("{cut}…")
}

/// A fake embedder whose words of one meaning share an axis, so "car" and "automobile" embed alike as a real model's do.
#[cfg(test)]
pub(crate) mod tests_support {
    use std::time::Duration;

    use super::super::embed::Embedder;
    use super::super::query::normalize;
    use crate::rpc::backend::BoxFuture;

    #[derive(Debug)]
    pub struct Meaning {
        delay: Option<Duration>,
    }

    impl Meaning {
        pub fn instant() -> Meaning {
            Meaning { delay: None }
        }

        pub fn after(delay: Duration) -> Meaning {
            Meaning {
                delay: (!delay.is_zero()).then_some(delay),
            }
        }
    }

    #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
    pub fn embed_text(text: &str) -> Vec<f32> {
        let groups: [&[&str]; 3] = [
            &["car", "automobile", "vehicle"],
            &["lunch", "meal", "noon"],
            &["guard", "refused"],
        ];
        let lower = text.to_lowercase();
        let v: Vec<f32> = groups
            .iter()
            .map(|g| g.iter().filter(|w| lower.contains(*w)).count() as f32)
            .collect();
        let mut v = v;
        v.push(if v.iter().all(|x| *x == 0.0) {
            1.0
        } else {
            0.0
        });
        normalize(v)
    }

    impl Embedder for Meaning {
        fn model(&self) -> &'static str {
            "fake"
        }
        fn embed(&self, texts: Vec<String>, _query: bool) -> BoxFuture<'_, Vec<Vec<f32>>> {
            Box::pin(async move {
                if let Some(delay) = self.delay {
                    tokio::time::sleep(delay).await;
                }
                Ok(texts.iter().map(|t| embed_text(t)).collect())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::tests_support::{Meaning, embed_text};
    use super::*;
    use crate::memory::corpus::{Doc, Source};
    use crate::memory::test_db;
    use crate::rpc::backend::BoxFuture;

    #[derive(Debug)]
    struct Prefers(&'static str);

    impl Reranker for Prefers {
        fn rerank(&self, _query: String, docs: Vec<String>) -> BoxFuture<'_, Vec<f32>> {
            let word = self.0;
            Box::pin(async move {
                Ok(docs
                    .iter()
                    .map(|d| if d.contains(word) { 1.0 } else { 0.0 })
                    .collect())
            })
        }
    }

    fn seeded() -> (Db, String) {
        let (db, key) = test_db();
        let docs: Vec<Doc> = [
            ("1#0", "The car was parked outside the garage"),
            ("2#0", "Lunch is at noon on fridays"),
            ("3#0", "The merge guard refused the push"),
        ]
        .iter()
        .map(|(r, t)| Doc {
            source: Source::Note,
            reference: (*r).to_owned(),
            text: (*t).to_owned(),
            tags: vec![],
            ts: 1.0,
        })
        .collect();
        store::sync(&db, &key, Source::Note, "", &docs).unwrap();
        for (id, text) in store::pending(&db, &key, "fake", 10).unwrap() {
            store::set_embedding(&db, id, &text, "fake", &embed_text(&text)).unwrap();
        }
        (db, key)
    }

    fn request(
        key: &str,
        query: &str,
        embedder: Option<Duration>,
        reranker: Option<&'static str>,
    ) -> Request {
        let embedder: Result<Arc<dyn Embedder>, String> = match embedder {
            Some(delay) => Ok(Arc::new(Meaning::after(delay))),
            None => Err("no model here".to_owned()),
        };
        let reranker: Result<Arc<dyn Reranker>, String> = match reranker {
            Some(word) => Ok(Arc::new(Prefers(word))),
            None => Err("memory.rerank is off".to_owned()),
        };
        Request {
            key: key.to_owned(),
            query: query.to_owned(),
            limit: 5,
            embedder,
            reranker,
            deadline: Duration::from_secs(10),
        }
    }

    fn texts(search: &Search) -> Vec<&str> {
        search.hits.iter().map(|h| h.doc.text.as_str()).collect()
    }

    #[tokio::test]
    async fn a_paraphrase_the_keywords_miss_is_found_by_meaning() {
        let (db, key) = seeded();
        let lexical_only = search(db, request(&key, "automobile", None, None))
            .await
            .unwrap();
        assert_eq!(lexical_only.hits.len(), 0);
        assert_eq!(
            lexical_only.vector,
            Stage::Skipped("no model here".to_owned())
        );
        let (db, key) = seeded();
        let hybrid = search(db, request(&key, "automobile", Some(Duration::ZERO), None))
            .await
            .unwrap();
        assert_eq!(texts(&hybrid)[0], "The car was parked outside the garage");
        assert_eq!(hybrid.vector, Stage::Used);
        assert_eq!(hybrid.hits[0].lexical, None);
        assert_eq!(hybrid.hits[0].vector.unwrap().0, 1);
    }

    #[tokio::test]
    async fn a_hit_in_both_rankings_carries_both_scores_and_leads() {
        let (db, key) = seeded();
        let found = search(
            db,
            request(&key, "guard refused", Some(Duration::ZERO), None),
        )
        .await
        .unwrap();
        let top = &found.hits[0];
        assert_eq!(top.doc.text, "The merge guard refused the push");
        assert_eq!(top.lexical.unwrap().0, 1);
        assert!(
            top.lexical.unwrap().1 > 0.0,
            "bm25 shown as a positive score"
        );
        assert_eq!(top.vector.unwrap().0, 1);
        assert!((top.rrf - 2.0 / 61.0).abs() < 1e-12);
        assert_eq!(
            found.lexical_query.as_deref(),
            Some(r#""guard"* OR "refused"*"#)
        );
        assert_eq!((found.docs, found.embedded), (3, 3));
    }

    /// Two docs the rankings disagree on: the keywords put the first one first (`guard` twice, short), the vectors the
    /// second (both of the query's car words). Their fused scores tie, and the keyword rank breaks the tie.
    fn split() -> (Db, String) {
        let (db, key) = test_db();
        let docs: Vec<Doc> = [
            ("1#0", "guard guard carpark"),
            ("2#0", "guard at the automobile vehicle depot entrance"),
        ]
        .iter()
        .map(|(r, t)| Doc {
            source: Source::Note,
            reference: (*r).to_owned(),
            text: (*t).to_owned(),
            tags: vec![],
            ts: 1.0,
        })
        .collect();
        store::sync(&db, &key, Source::Note, "", &docs).unwrap();
        for (id, text) in store::pending(&db, &key, "fake", 10).unwrap() {
            store::set_embedding(&db, id, &text, "fake", &embed_text(&text)).unwrap();
        }
        (db, key)
    }

    #[tokio::test]
    async fn the_reranker_decides_between_hits_the_two_rankings_split_on() {
        let query = "guard vehicles automobiles";
        let (db, key) = split();
        let fused = search(db, request(&key, query, Some(Duration::ZERO), None))
            .await
            .unwrap();
        assert_eq!(
            texts(&fused),
            vec![
                "guard guard carpark",
                "guard at the automobile vehicle depot entrance"
            ]
        );
        assert_eq!(fused.hits[0].lexical.unwrap().0, 1);
        assert_eq!(fused.hits[1].vector.unwrap().0, 1);
        let (db, key) = split();
        let reranked = search(
            db,
            request(&key, query, Some(Duration::ZERO), Some("depot")),
        )
        .await
        .unwrap();
        assert_eq!(reranked.rerank, Stage::Used);
        assert_eq!(
            texts(&reranked)[0],
            "guard at the automobile vehicle depot entrance"
        );
        assert_eq!(reranked.hits[0].rerank, Some(1.0));
        assert!(reranked.hits[0].score > reranked.hits[1].score);
    }

    fn hit(source: &str, text: &str, lexical: Option<usize>, vector: Option<usize>) -> Hit {
        Hit {
            doc: StoredDoc {
                id: 1,
                source: source.to_owned(),
                reference: "r#0".to_owned(),
                text: text.to_owned(),
                tags: vec![],
                ts: 1.0,
            },
            lexical: lexical.map(|rank| (rank, 1.0)),
            vector: vector.map(|rank| (rank, 0.9)),
            rrf: 0.0,
            rerank: None,
            score: 0.0,
        }
    }

    fn found(query: &str, vector: Stage, hits: Vec<Hit>) -> Search {
        Search {
            query: query.to_owned(),
            lexical_query: None,
            vector,
            rerank: Stage::Skipped("off".to_owned()),
            docs: hits.len(),
            embedded: hits.len(),
            hits,
        }
    }

    #[test]
    fn a_dispatch_carries_only_what_both_rankings_rank_high() {
        let hits = vec![
            hit("note", "both high", Some(2), Some(AGREE_RANK)),
            hit("note", "keywords only", Some(1), None),
            hit("note", "meaning only", None, Some(1)),
            hit("note", "deep in one", Some(1), Some(AGREE_RANK + 1)),
        ];
        let search = found("Fix A\nbrief", Stage::Used, hits.clone());
        let kept: Vec<&str> = dispatch_facts(&search)
            .iter()
            .map(|h| h.doc.text.as_str())
            .collect();
        assert_eq!(kept, vec!["both high"]);
        // Without vectors the keyword ranking stands alone.
        let search = found("Fix A\nbrief", Stage::Skipped("no model".to_owned()), hits);
        let kept: Vec<&str> = dispatch_facts(&search)
            .iter()
            .map(|h| h.doc.text.as_str())
            .collect();
        assert_eq!(kept, vec!["both high", "keywords only", "deep in one"]);
    }

    #[test]
    fn a_dispatch_never_carries_its_own_tickets_brief() {
        let hits = vec![
            hit("subject", "[fix-a] Fix A\nThe brief.", Some(1), Some(1)),
            hit(
                "subject",
                "[fix-b] Fix A again\nAnother brief.",
                Some(2),
                Some(2),
            ),
            hit(
                "note",
                "[fix-a] note by Ann:\nChose retries: 3.",
                Some(3),
                Some(3),
            ),
        ];
        let search = found("Fix A\nThe brief.", Stage::Used, hits);
        let kept: Vec<&str> = dispatch_facts(&search)
            .iter()
            .map(|h| h.doc.text.lines().next().unwrap())
            .collect();
        assert_eq!(kept, vec!["[fix-b] Fix A again", "[fix-a] note by Ann:"]);
    }

    #[tokio::test(start_paused = true)]
    async fn past_the_deadline_the_embedding_is_dropped_and_the_keywords_answer() {
        let (db, key) = seeded();
        let mut req = request(&key, "guard", Some(Duration::from_secs(60)), None);
        req.deadline = Duration::from_secs(2);
        let found = search(db, req).await.unwrap();
        assert!(
            matches!(&found.vector, Stage::Skipped(why) if why.contains("deadline")),
            "{:?}",
            found.vector
        );
        assert_eq!(texts(&found), vec!["The merge guard refused the push"]);
        assert_eq!(found.hits[0].vector, None);
    }

    #[tokio::test]
    async fn no_embedded_document_is_said_and_keywords_still_answer() {
        let (db, key) = test_db();
        let docs = [Doc {
            source: Source::Pin,
            reference: "P#0".to_owned(),
            text: "guard note".to_owned(),
            tags: vec![],
            ts: 1.0,
        }];
        store::sync(&db, &key, Source::Pin, "", &docs).unwrap();
        let found = search(db, request(&key, "guard", Some(Duration::ZERO), None))
            .await
            .unwrap();
        assert!(
            matches!(&found.vector, Stage::Skipped(why) if why.contains("no document is embedded"))
        );
        assert_eq!(texts(&found), vec!["guard note"]);
    }

    #[tokio::test]
    async fn a_record_of_several_chunks_is_one_hit_its_best_chunk() {
        let (db, key) = test_db();
        let docs: Vec<Doc> = [
            ("a#0", "guard one"),
            ("a#1", "guard guard two"),
            ("b#0", "guard three"),
        ]
        .iter()
        .map(|(r, t)| Doc {
            source: Source::Subject,
            reference: (*r).to_owned(),
            text: (*t).to_owned(),
            tags: vec![],
            ts: 1.0,
        })
        .collect();
        store::sync(&db, &key, Source::Subject, "", &docs).unwrap();
        let found = search(db, request(&key, "guard", None, None))
            .await
            .unwrap();
        let ids: Vec<String> = found.hits.iter().map(|h| document_id(&h.doc)).collect();
        assert_eq!(ids, vec!["subject/a", "subject/b"]);
        assert_eq!(found.hits[0].doc.text, "guard guard two");
    }

    #[tokio::test]
    async fn the_recall_and_explain_shapes_name_the_scores() {
        let (db, key) = seeded();
        let found = search(db, request(&key, "guard", Some(Duration::ZERO), None))
            .await
            .unwrap();
        let rows = recall_rows(&found);
        assert_eq!(rows[0]["text"], "The merge guard refused the push");
        assert_eq!(rows[0]["type"], "note");
        assert_eq!(rows[0]["document_id"], "note/3");
        let shown = explain(&found);
        assert_eq!(shown["hits"][0]["lexical"]["rank"], 1);
        assert!(shown["hits"][0]["vector"]["cosine"].as_f64().unwrap() > 0.9);
        assert_eq!(shown["vector"], "used");
        assert_eq!(shown["rerank"], "skipped: memory.rerank is off");
        assert_eq!(excerpt(&"word ".repeat(100)).chars().count(), 161);
    }
}
