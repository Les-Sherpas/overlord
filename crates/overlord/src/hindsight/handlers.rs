//! The hindsight domain's job, both ends: [`queue_retain`] queues it, and its handler is the one bank call behind its
//! own config boundary.
//! `hindsight.retain` runs with [`VERB_TIMEOUT`]: a recall's tail (40 s observed) gets the verb's headroom.

use std::sync::Arc;

use overlord_core::{Error, RealExec};
use overlord_db::Db;
use serde_json::{Map, Value};

use crate::hindsight::bank::{Bank, VERB_TIMEOUT};
use crate::jobs::queue::enqueue;
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::swarm::hooks::Hooks;

/// Queue a retain for overlordd's consumers, which retry it while the server is down; `None` while `hooks` are off
/// for `key`. Never fails: a queue that cannot be written logs `hindsight: skipped <what>: queue unreachable: …`.
pub fn queue_retain(
    db: &Db,
    hooks: &dyn Hooks,
    key: &str,
    items: Vec<Value>,
    what: &str,
    now: f64,
) -> Option<String> {
    if !hooks.hooks_enabled(key) {
        return None;
    }
    let mut payload = Map::new();
    payload.insert("items".to_owned(), Value::Array(items));
    payload.insert("key".to_owned(), Value::from(key));
    match enqueue(db, "hindsight.retain", &payload, now) {
        Ok(id) => Some(id),
        Err(e) => {
            tracing::info!(
                "hindsight: skipped {what}: queue unreachable: {}",
                e.message()
            );
            None
        }
    }
}

/// `hindsight.retain`: payload `{key, items}`; the server's answer is the job's result.
pub async fn hindsight_retain(p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let key = p.get("key").and_then(Value::as_str);
    let items = p.get("items").and_then(Value::as_array);
    let (Some(key), Some(items)) = (key, items) else {
        return Err(Error::internal(
            "hindsight.retain: payload needs a key and items",
        ));
    };
    let bank = Bank::of(&deps.env, Arc::new(RealExec::new(deps.env.clone())))?;
    bank.retain(key, items.clone(), false, VERB_TIMEOUT).await
}

/// The job table this layer adds (`HINDSIGHT_HANDLERS`).
pub fn hindsight_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("hindsight.retain", handler(hindsight_retain))]
}
