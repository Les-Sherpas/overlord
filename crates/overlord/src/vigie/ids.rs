//! `overlord id` while Vigie is on (design spec §5): Overlord's tables (tickets and pins), then Vigie's `GET /v1/ids/{id}`, each hit led by its kind and a to-do's key written
//! `todo:<id>`. `todo:<id>` asks only Vigie. Vigie not answering leaves Overlord's hits and a note.

use overlord_core::Error;
use overlord_core::json::repr;
use serde_json::{Map, Value, json};

use super::verbs::{caller_in, ids};
use crate::cli::{Ctx, Output};
use crate::swarm::which_id::which_id;

/// Vigie's hit as `overlord id` prints a hit: kind, id, a key typed with its kind, old id, title.
fn typed(hit: &Value) -> Value {
    let field = |name: &str| hit.get(name).cloned().unwrap_or(Value::Null);
    let kind = hit.get("kind").and_then(Value::as_str).unwrap_or_default();
    let id = hit.get("id").and_then(Value::as_str).unwrap_or_default();
    let mut out = Map::new();
    out.insert("kind".to_owned(), field("kind"));
    out.insert("id".to_owned(), field("id"));
    out.insert("key".to_owned(), json!(format!("{kind}:{id}")));
    out.insert("old_id".to_owned(), field("old_id"));
    out.insert("title".to_owned(), field("title"));
    Value::Object(out)
}

/// What `--id` names: Overlord's hits, then Vigie's.
pub async fn which(ctx: Ctx) -> Result<Output, Error> {
    let given = ctx.required("id")?.to_owned();
    let caller = caller_in(&ctx)?;
    if let Some(todo) = given.strip_prefix("todo:") {
        let hits: Vec<Value> = ids(&ctx.env, &caller, todo).await?.unwrap_or_default();
        if hits.is_empty() {
            return Err(Error::refused(format!("no to-do {} in Vigie", repr(todo))));
        }
        return Ok(Output::Json(Value::Array(hits.iter().map(typed).collect())));
    }
    let overlord = which_id(ctx.db()?, ctx.key()?, &given);
    let vigie = match ids(&ctx.env, &caller, &given).await {
        Ok(hits) => hits.unwrap_or_default(),
        Err(Error::Unavailable(_)) => {
            tracing::info!("to-dos not searched: Vigie unreachable");
            Vec::new()
        }
        Err(e) => return Err(e),
    };
    let mut hits = match overlord {
        Ok(hits) => hits
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()?,
        Err(e) if e.is_refusal() && !vigie.is_empty() => Vec::new(),
        Err(e) => return Err(e),
    };
    for hit in &vigie {
        let id = hit.get("id").and_then(Value::as_str).unwrap_or_default();
        let kind = hit.get("kind").and_then(Value::as_str).unwrap_or_default();
        if id != given {
            tracing::info!("{given} is the old id of {kind} {id}");
        }
        hits.push(typed(hit));
    }
    Ok(Output::Json(Value::Array(hits)))
}
