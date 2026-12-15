//! The job types, registry and db wiring, and the handlers' startup check: what a job handler is, what it is given
//! ([`JobDeps`]), and the table the queue dispatches through ([`JobTables`]). The queue is [`queue`], the declared
//! actions [`actions`]; the domains' tables are gathered by the daemon's composition root (`daemon::compose`).
//!
//! TS's global `HANDLERS` registry is a value here: the daemon composes it once at startup ([`JobTables::compose`],
//! TS's load-time check) and hands it to each consumer; a test builds its own ([`JobTables::unchecked`]). TS's
//! `withDb` is the consumer's own handle in [`JobDeps::db`] (plan Decision 1).

pub mod actions;
pub mod poll;
pub mod queue;

use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use overlord_core::json::stringify;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;
use serde_json::Value;

use crate::notice::Notify;

/// A job's payload: a JSON object.
pub type JobPayload = serde_json::Map<String, Value>;

/// The workspace a job's payload names: `String(p.key ?? "")`.
pub fn payload_key(p: &JobPayload) -> String {
    match p.get("key") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(key)) => key.clone(),
        Some(other) => stringify(other),
    }
}

/// What a handler needs from outside itself, passed in rather than read from a global.
#[derive(Clone, Debug)]
pub struct JobDeps {
    /// The consumer's own handle; never hold its guard across an await.
    pub db: Arc<Mutex<Db>>,
    /// What a job tells a session (`notice`).
    pub notify: Arc<dyn Notify>,
    pub env: Env,
    pub clock: Arc<dyn Clock>,
    /// overlordd's session host (a handler that rebriefs acts on the sessions through it).
    pub rpc: Arc<dyn crate::rpc::backend::Backend>,
}

/// A handler's run: its JSON result, or the error the queue stores.
pub type JobFuture = Pin<Box<dyn Future<Output = Result<Value, Error>> + Send>>;

/// One job type's code.
pub type JobHandler = Arc<dyn Fn(JobPayload, JobDeps) -> JobFuture + Send + Sync>;

/// A [`JobHandler`] from an async function or closure.
pub fn handler<F, Fut>(f: F) -> JobHandler
where
    F: Fn(JobPayload, JobDeps) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, Error>> + Send + 'static,
{
    Arc::new(move |payload, deps| Box::pin(f(payload, deps)))
}

/// The handler of every job type the queue runs, by action.
pub struct JobTables {
    handlers: BTreeMap<&'static str, JobHandler>,
}

impl fmt::Debug for JobTables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobTables")
            .field("actions", &self.handlers.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl JobTables {
    /// Every domain's table merged, after `handlers.ts`'s startup check: no action in two tables, and the
    /// registered actions are exactly [`actions::JOB_ACTIONS`]. TS's texts; a plain error, as TS throws a plain `Error` at load.
    pub fn compose(parts: Vec<Vec<(&'static str, JobHandler)>>) -> Result<JobTables, Error> {
        let names: Vec<&str> = parts.iter().flatten().map(|(name, _)| *name).collect();
        let twice: Vec<&str> = names
            .iter()
            .enumerate()
            .filter(|(at, name)| names.iter().position(|n| n == *name) != Some(*at))
            .map(|(_, name)| *name)
            .collect();
        if !twice.is_empty() {
            return Err(Error::internal(format!(
                "job action in two domain tables: {}",
                twice.join(", ")
            )));
        }
        let mut registered = names;
        registered.sort_unstable();
        let mut declared: Vec<&str> = actions::JOB_ACTIONS.to_vec();
        declared.sort_unstable();
        let (registered, declared) = (registered.join(","), declared.join(","));
        if registered != declared {
            return Err(Error::internal(format!(
                "job actions out of step with the registry:\n  registered: {registered}\n  declared:   {declared}"
            )));
        }
        Ok(JobTables::unchecked(parts.into_iter().flatten().collect()))
    }

    /// The tables as given, unchecked (tests; a later entry for the same action wins).
    pub fn unchecked(parts: Vec<(&'static str, JobHandler)>) -> JobTables {
        JobTables {
            handlers: parts.into_iter().collect(),
        }
    }

    /// The handler of `kind`; none for a type no table has.
    pub fn get(&self, kind: &str) -> Option<&JobHandler> {
        self.handlers.get(kind)
    }
}
