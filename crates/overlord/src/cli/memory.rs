//! `overlord memory init|retain|recall|search`, the workspace's memory, by its `memory.backend`: `hindsight` is the
//! workspace's Hindsight bank, `local` the in-process index in overlord's own database, `off` refuses. Each failure
//! reaches the verb as a refusal (`as_verb`).

use std::fmt::Write as _;

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

use super::{Ctx, Handler, Output, Registry};
use crate::hindsight::bank::{
    Bank, ItemOptions, VERB_TIMEOUT, as_verb, bank_summary, items_from, recall_fields,
};
use crate::memory::corpus::{CHUNK_CHARS, Doc, Source, chunks};
use crate::memory::embed::{embedder_for, reranker_for};
use crate::memory::hooks::queue_index;
use crate::memory::index::{embed_pending, index};
use crate::memory::recall::{Request, Search, explain, recall_rows, search};
use crate::memory::{Backend, backend, refused_off, store};

/// The most hits one local recall returns, and how many it reads when asked for tags it filters afterwards.
const RECALL_MAX: usize = 20;
const RECALL_TAGGED_READ: usize = 100;

/// The verb's workspace key and its memory backend; the db is handed back for the local backend and closed otherwise.
fn route(ctx: &mut Ctx) -> Result<(Backend, String, Option<Db>), Error> {
    let key = ctx.key()?.to_owned();
    let db = ctx.take_db()?;
    let chosen = backend(&db, &key)?;
    Ok((chosen, key, (chosen == Backend::Local).then_some(db)))
}

async fn init(mut ctx: Ctx) -> Result<Output, Error> {
    let routed = route(&mut ctx).map_err(as_verb)?;
    let (chosen, key, db) = routed;
    let (env, exec) = (ctx.env.clone(), ctx.exec.clone());
    let made = async move {
        match (chosen, db) {
            (Backend::Off, _) => Err(refused_off()),
            (Backend::Local, Some(db)) => {
                let embedder = embedder_for(&env, &db, &key);
                let reranker = reranker_for(&env, &db, &key);
                let report = index(db, &key, embedder, reranker).await?;
                let mut out = Map::new();
                out.insert("backend".to_owned(), Value::from("local"));
                if let Value::Object(fields) = report.json() {
                    out.extend(fields);
                }
                Ok(Value::Object(out))
            }
            _ => bank_summary(&key, Bank::of(&env, exec)?.ensure_bank(&key).await?),
        }
    };
    made.await.map(Output::Json).map_err(as_verb)
}

/// The retained items as local docs: each item's content (headed by its context) chunked, keyed by its document id,
/// so retaining a document id again replaces it. An item without an id is keyed by its content's hash: two different
/// items never replace each other, and the same text retained twice is stored once. Refused: an item without a
/// `content` text (it would store nothing), and a document id holding `#` (the chunk separator of a doc's ref).
fn local_docs(items: &[Value], now: f64) -> Result<Vec<(String, Vec<Doc>)>, Error> {
    items
        .iter()
        .map(|item| {
            let content = item
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|content| !content.is_empty())
                .ok_or_else(|| Error::refused("--file: every item needs a non-empty `content` text"))?;
            let id = match item
                .get("document_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            {
                Some(id) if id.contains('#') => {
                    return Err(Error::refused(format!(
                        "document id {id:?} holds `#`, which the local memory keeps for a document's chunks: name it without"
                    )));
                }
                Some(id) => id.to_owned(),
                None => {
                    let digest = Sha256::digest(content.as_bytes());
                    let hex = digest.iter().take(8).fold(String::new(), |mut hex, byte| {
                        let _ = write!(hex, "{byte:02x}");
                        hex
                    });
                    format!("text-{hex}")
                }
            };
            let tags: Vec<String> =
                item.get("tags")
                    .and_then(Value::as_array)
                    .map_or_default(|t| {
                        t.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
            let head = item
                .get("context")
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty());
            let docs = chunks(content, CHUNK_CHARS)
                .into_iter()
                .enumerate()
                .map(|(n, part)| Doc {
                    source: Source::Retain,
                    reference: format!("{id}#{n}"),
                    text: head.map_or_else(|| part.clone(), |h| format!("{h}\n{part}")),
                    tags: tags.clone(),
                    ts: now,
                })
                .collect();
            Ok((id, docs))
        })
        .collect()
}

async fn retain(mut ctx: Ctx) -> Result<Output, Error> {
    let routed = route(&mut ctx).map_err(as_verb)?;
    let (chosen, key, db) = routed;
    let (env, exec, now, wait) = (
        ctx.env.clone(),
        ctx.exec.clone(),
        ctx.now,
        ctx.args.flag("wait"),
    );
    // `--file`: `-` is stdin; decoded as `readFileSync(…, "utf8")` decodes.
    let items = ctx
        .inputs
        .text(ctx.args.str("file").unwrap_or("-"))
        .and_then(|text| {
            let opts = ItemOptions {
                document_id: ctx.args.str("documentId"),
                context: ctx.args.str("context"),
                tag: ctx.args.strs("tag").unwrap_or_default(),
            };
            items_from(&text, &opts)
        });
    let stored = async move {
        if chosen == Backend::Off {
            return Err(refused_off());
        }
        let items = items?;
        let Some(mut db) = db else {
            return Bank::of(&env, exec)?
                .retain(&key, items, wait, VERB_TIMEOUT)
                .await;
        };
        let docs = local_docs(&items, now)?;
        for (id, docs) in &docs {
            store::sync(&db, &key, Source::Retain, &format!("{id}#"), docs)?;
        }
        let mut out = Map::new();
        out.insert("backend".to_owned(), Value::from("local"));
        out.insert(
            "documents".to_owned(),
            json!(docs.iter().map(|d| d.0.clone()).collect::<Vec<_>>()),
        );
        if wait {
            let embedder = embedder_for(&env, &db, &key);
            let (done, waiting, stopped) = embed_pending(&mut db, &key, embedder).await?;
            out.insert("embedded".to_owned(), json!(done));
            out.insert("not_embedded".to_owned(), json!(waiting));
            if let Some(why) = stopped {
                out.insert("embeddings".to_owned(), json!(format!("skipped: {why}")));
            }
        } else {
            queue_index(&db, &key, now);
        }
        Ok(Value::Object(out))
    };
    stored.await.map(Output::Json).map_err(as_verb)
}

/// A local search of `query` with the workspace's seams, bounded by the verb's timeout.
async fn local_search(
    env: &Env,
    db: Db,
    key: &str,
    query: &str,
    limit: usize,
) -> Result<Search, Error> {
    let embedder = embedder_for(env, &db, key);
    let reranker = reranker_for(env, &db, key);
    search(
        db,
        Request {
            key: key.to_owned(),
            query: query.to_owned(),
            limit,
            embedder,
            reranker,
            deadline: VERB_TIMEOUT,
        },
    )
    .await
}

/// `maxTokens` as a hit count: a hit costs about its text's length over four.
fn within_tokens(mut search: Search, tags: &[String], max_tokens: i64) -> Search {
    if !tags.is_empty() {
        search
            .hits
            .retain(|h| tags.iter().any(|t| h.doc.tags.contains(t)));
    }
    let budget = usize::try_from(max_tokens).unwrap_or(0).saturating_mul(4);
    let mut spent = 0;
    let mut kept = 0;
    for hit in &search.hits {
        spent += hit.doc.text.chars().count();
        if kept > 0 && spent > budget {
            break;
        }
        kept += 1;
    }
    search.hits.truncate(kept.min(RECALL_MAX));
    search
}

async fn recall(mut ctx: Ctx) -> Result<Output, Error> {
    let routed = route(&mut ctx).map_err(as_verb)?;
    let (chosen, key, db) = routed;
    let (env, exec) = (ctx.env.clone(), ctx.exec.clone());
    let query = ctx.required("query").map(str::to_owned);
    let tags: Vec<String> = ctx.args.strs("tag").unwrap_or_default().to_vec();
    let max_tokens = ctx.args.int("maxTokens").unwrap_or(2048);
    let found = async move {
        let query = query?;
        if chosen == Backend::Off {
            return Err(refused_off());
        }
        let results = match db {
            Some(db) => {
                let read = if tags.is_empty() {
                    RECALL_MAX
                } else {
                    RECALL_TAGGED_READ
                };
                let found = local_search(&env, db, &key, &query, read).await?;
                recall_rows(&within_tokens(found, &tags, max_tokens))
            }
            None => {
                Bank::of(&env, exec)?
                    .recall(&key, &query, &tags, max_tokens, VERB_TIMEOUT)
                    .await?
            }
        };
        Ok(Output::Json(Value::Array(recall_fields(&results))))
    };
    found.await.map_err(as_verb)
}

async fn search_verb(mut ctx: Ctx) -> Result<Output, Error> {
    let routed = route(&mut ctx).map_err(as_verb)?;
    let (chosen, key, db) = routed;
    let env = ctx.env.clone();
    let query = ctx.required("query").map(str::to_owned);
    let limit = usize::try_from(ctx.args.int("limit").unwrap_or(10))
        .unwrap_or(10)
        .clamp(1, RECALL_MAX);
    let shown = async move {
        let query = query?;
        match (chosen, db) {
            (Backend::Off, _) => Err(refused_off()),
            (Backend::Local, Some(db)) => {
                let found = local_search(&env, db, &key, &query, limit).await?;
                Ok(Output::Json(explain(&found)))
            }
            _ => Err(Error::refused(
                "memory search shows the local index's scores; the Hindsight bank returns none. Use `memory_recall`, or set memory.backend to local",
            )),
        }
    };
    shown.await.map_err(as_verb)
}

/// Replace the stubs of the `memory` verbs.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("memory init", Handler::async_fn(init))?;
    registry.set("memory retain", Handler::async_fn(retain))?;
    registry.set("memory recall", Handler::async_fn(recall))?;
    registry.set("memory search", Handler::async_fn(search_verb))?;
    Ok(())
}
