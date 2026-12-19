//! The loop that refreshes lenses: every few seconds, each lens whose accepted script is due runs once
//! through the close conditions' runner ([`run_api_script`]) on a condition token minted for that run and revoked after
//! it (GET on the public API of its workspace, and this lens's egress fetch, `ovl_fetch`, through which it calls
//! external APIs with the lens's consented secrets), within `idleness.probe-timeout-seconds`. Its `OVERLORD_LENS` names
//! the lens. Exit 0 with at most 65536 characters on stdout is the lens's new HTML; anything else is its error, the last
//! good HTML kept.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt as _;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;

use super::actions::{MAX_BODY, js_len};
use super::store::lint_problem;
use super::store::{self, DueRun};
use super::templates;
use crate::config::stored::{PROBE_TIMEOUT_SECONDS, PROBE_TIMEOUT_SETTING};
use crate::daemon::Loop;
use crate::idleness::probes::{ApiScriptCall, ScriptEnd, run_api_script, tail};
use crate::locks::lock;
use crate::store::stored::stored_int;
use crate::store::tokens::{issue_lens_token, revoke_token};
use crate::store::workspaces::workspace_keys;

/// How often the loop looks for due scripts: well under the shortest interval.
const TICK: Duration = Duration::from_secs(5);
/// How many scripts run at once.
const AT_ONCE: usize = 4;

/// What a run's end says for the lens: its HTML, or why it shows none.
///
/// With a `template`, stdout is a JSON object of the template's fields and the HTML is its rendering.
pub fn html_of(end: ScriptEnd, template: Option<&str>) -> Result<String, String> {
    match end {
        ScriptEnd::Exited {
            code: Some(0),
            stdout,
            ..
        } => {
            let html = match template {
                None => stdout,
                Some(name) => {
                    let fields: serde_json::Value = serde_json::from_str(&stdout).map_err(|e| {
                        format!("its output is no JSON object of `{name}`'s fields: {e}")
                    })?;
                    let fields = fields.as_object().ok_or_else(|| {
                        format!("its output is no JSON object of `{name}`'s fields")
                    })?;
                    templates::render(name, fields).map_err(|e| e.message().to_owned())?
                }
            };
            let units = js_len(&html);
            if units > MAX_BODY {
                Err(format!(
                    "its output is {units} characters, over {MAX_BODY}: print less"
                ))
            } else if let Some(problem) = lint_problem(&html) {
                Err(format!("its output is refused: {problem}"))
            } else {
                Ok(html)
            }
        }
        ScriptEnd::Exited {
            code,
            stdout,
            stderr,
        } => {
            let out = tail(&format!("{stdout}{stderr}"));
            Err(match code {
                Some(code) => format!("exit {code}: {out}"),
                None => format!("killed by a signal: {out}"),
            })
        }
        ScriptEnd::TimedOut(s) => Err(format!("timed out after {s}s")),
        ScriptEnd::Failed(why) => Err(why),
    }
}

/// Run lens `run.id`'s script of workspace `key` once and record what it gave, at `now()` after the run.
pub async fn refresh_one(
    env: &Env,
    db: &Mutex<Db>,
    key: &str,
    run: &DueRun,
    now: &(dyn Fn() -> f64 + Send + Sync),
) -> Result<(), Error> {
    let (token, timeout_s) = {
        let db = lock(db);
        let token = issue_lens_token(&db, key, &run.id, now())?;
        let timeout = stored_int(&db, key, PROBE_TIMEOUT_SETTING, PROBE_TIMEOUT_SECONDS)?;
        (token, u32::try_from(timeout).unwrap_or(1))
    };
    let vars = [("OVERLORD_LENS".to_owned(), run.id.clone())];
    let call = ApiScriptCall {
        key,
        token: &token,
        vars: &vars,
        timeout_s,
    };
    let html = html_of(
        run_api_script(env, &run.script, &call).await,
        run.template.as_deref(),
    );
    let db = lock(db);
    let revoked = revoke_token(&db, &token, now());
    store::record_run(
        &db,
        key,
        &run.id,
        html.as_deref().map_err(String::as_str),
        now(),
    )?;
    revoked
}

/// The daemon's `lenses` loop.
pub struct LensLoop {
    db: Arc<Mutex<Db>>,
    env: Env,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for LensLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LensLoop").finish_non_exhaustive()
    }
}

impl LensLoop {
    pub fn new(db: Db, env: Env, clock: Arc<dyn Clock>) -> LensLoop {
        LensLoop {
            db: Arc::new(Mutex::new(db)),
            env,
            clock,
        }
    }

    /// One pass: every workspace's due scripts, [`AT_ONCE`] at a time. A failure is logged and the others run.
    pub async fn once(&self) {
        let now = self.clock.now();
        let due: Vec<(String, DueRun)> = {
            let db = lock(&self.db);
            let keys = match workspace_keys(&db) {
                Ok(keys) => keys,
                Err(e) => {
                    tracing::info!("lenses: {}", e.message());
                    return;
                }
            };
            keys.into_iter()
                .flat_map(|key| match store::due(&db, &key, now) {
                    Ok(runs) => runs.into_iter().map(|r| (key.clone(), r)).collect(),
                    Err(e) => {
                        tracing::info!("lenses: {key}: {}", e.message());
                        Vec::new()
                    }
                })
                .collect()
        };
        let clock = Arc::clone(&self.clock);
        let now = move || clock.now();
        futures_util::stream::iter(due)
            .for_each_concurrent(AT_ONCE, |(key, run)| {
                let now = &now;
                async move {
                    if let Err(e) = refresh_one(&self.env, &self.db, &key, &run, now).await {
                        tracing::info!("lenses: {key} {}: {}", run.id, e.message());
                    }
                }
            })
            .await;
    }
}

impl Loop for LensLoop {
    fn name(&self) -> &'static str {
        "lenses"
    }

    fn interval(&self) -> Duration {
        TICK
    }

    fn pass(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.once())
    }
}
