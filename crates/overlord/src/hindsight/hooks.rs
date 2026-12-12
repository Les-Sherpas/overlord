//! What rides on other verbs. A retain that cannot reach the server goes through the job queue,
//! which retries it; a recall for a dispatch is best-effort and logs `hindsight: skipped …` instead of failing the verb
//! that needed it. [`outcome_item`] is TS's `onDone` item: the outcome of a closed ticket, which
//! `memory::hooks::RetainOutcome` retains through the queue when the backend is Hindsight.

use std::sync::Arc;

use overlord_core::{Env, Error, RealExec};
use serde_json::{Value, json};

use crate::hindsight::bank::{Bank, CONTEXT_FACTS, TIMEOUT, hooks_enabled};
use crate::rpc::backend::BoxFuture;
use crate::store::tickets::Ticket;
use crate::swarm::hooks::Hooks;

/// Hindsight's [`Hooks`] for a swarm: the workspace's bank, reached with the mcp.json of `env`.
#[derive(Debug)]
pub struct HindsightHooks {
    env: Env,
    bank: Bank,
}

impl HindsightHooks {
    /// Production: `<agent dir>/mcp.json`, its header commands run by a [`RealExec`] over `env`.
    pub fn of(env: &Env) -> Result<HindsightHooks, Error> {
        Ok(HindsightHooks::over(
            env,
            Bank::of(env, Arc::new(RealExec::new(env.clone())))?,
        ))
    }

    /// The hooks over `bank`: a test's own, whose header commands run nothing.
    pub fn over(env: &Env, bank: Bank) -> HindsightHooks {
        HindsightHooks {
            env: env.clone(),
            bank,
        }
    }

    /// `contextBlock`: the facts a dispatch carries, as one markdown block; empty when there are none or the server
    /// is down (logged).
    async fn context(&self, key: &str, query: &str) -> String {
        if !hooks_enabled(&self.env, key) {
            return String::new();
        }
        let results = match self.bank.recall(key, query, &[], 1024, TIMEOUT).await {
            Ok(results) => results,
            Err(e) => {
                tracing::info!("hindsight: skipped recall for dispatch: {}", e.message());
                return String::new();
            }
        };
        let lines: Vec<String> = results
            .iter()
            .take(CONTEXT_FACTS)
            .filter_map(|r| r.get("text")?.as_str())
            .filter(|text| !text.is_empty())
            .map(|text| format!("- {text}"))
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        format!(
            "\n\n## Workspace memory (Hindsight, recalled for this subject; may be stale)\n{}\n\n\
             More: the `hindsight` MCP tools (`recall`, `retain`) work on this workspace's bank only.",
            lines.join("\n")
        )
    }
}

impl Hooks for HindsightHooks {
    fn context_block<'a>(&'a self, key: &'a str, query: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async move { Ok(self.context(key, query).await) })
    }

    /// `onCreate`: a workspace's bank is made when it is created. A down server is logged, never raised.
    fn on_create<'a>(&'a self, key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.hooks_enabled(key)
                && let Err(e) = self.bank.ensure_bank(key).await
            {
                tracing::info!("hindsight: skipped ensure bank: {}", e.message());
            }
            Ok(())
        })
    }

    fn hooks_enabled(&self, key: &str) -> bool {
        hooks_enabled(&self.env, key)
    }
}

/// A closed ticket's outcome as one retain item (TS `outcomeItem`, without a status: tickets have none).
pub fn outcome_item(ticket: &Ticket) -> Value {
    let session = ticket.session.as_deref().unwrap_or("None");
    let mut tags = vec![
        "kind:subject-outcome".to_owned(),
        format!("subject:{}", ticket.slug),
    ];
    if let Some(session) = &ticket.session {
        tags.push(format!("session:{session}"));
    }
    json!({
        "content": format!(
            "Subject [{}] \"{}\" was completed by session {session}.",
            ticket.slug, ticket.title
        ),
        "context": "overlord subject outcome",
        "document_id": format!("subject/{}", ticket.slug),
        "tags": tags,
    })
}
