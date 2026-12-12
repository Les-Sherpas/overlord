//! The hindsight domain's job handler, the one bank call behind its own config boundary.
//! `hindsight.retain` runs with [`VERB_TIMEOUT`]: a recall's tail (40 s observed) gets the verb's headroom.

use std::sync::Arc;

use overlord_core::{Error, RealExec};
use serde_json::Value;

use crate::hindsight::bank::{Bank, VERB_TIMEOUT};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};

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
