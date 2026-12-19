//! The boot loop's `mcp-logins` pass: every `mcp-auth.check-every-seconds`, each HTTP server of `mcp.json` is asked of omp
//! ([`probe`]). omp renews an expiring token when it connects, so a token never lapses between two sessions; a server omp
//! is refused at for want of a login, and some role of some workspace starts with, is listed in the one host alert
//! [`ALERT_KEY`] ("2 MCP logins expired", its why naming the servers and the command to log in again), rewritten as the
//! set changes and cleared once the set is empty. omp's logins are the host's, so the alert shows on every workspace's
//! panel. A server omp could not ask (an error) keeps its place in the alert it has.
//!
//! [`reload_sessions`] is what a completed login runs: every running session told `/mcp reload` once its turn ends, so
//! a server it mounted without a token (disconnected, no tools) connects with the new one. Both clocks it runs on
//! (`mcp-auth.check-every-seconds`, `mcp-auth.reload-limit-seconds`) are host-wide settings.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use overlord_core::exec::Exec;
use overlord_core::{Env, Error};

use super::probe::{LoginState, ServerState, probe};
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::session_access::role_used_servers;
use crate::session_host::SessionHost;
use crate::store::host_alerts;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// The host alert of the expired logins.
pub const ALERT_KEY: &str = "mcp-logins";

/// What the alert's why says before the server names, after the command.
const LOG_IN_AGAIN: &str = " to log in again: ";

fn title(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map_or_default(|first| first.to_uppercase().chain(chars).collect())
}

/// The `what` of the alert of the expired logins of `names`: `Slack login expired`, `2 MCP logins expired`. Short
/// whatever the number of servers, so no cut of it can lose a name.
pub fn expired_title(names: &[&str]) -> String {
    match names {
        [name] => format!("{} login expired", title(name)),
        _ => format!("{} MCP logins expired", names.len()),
    }
}

/// The `why` of that alert, which ends on the server names: ``Run `overlord mcp-auth status` to log in again: Apify,
/// Slack``; one server names its own login command.
pub fn expired_why(names: &[&str]) -> String {
    let cmd = match names {
        [name] => shlex::try_quote(name).map_or_else(
            |_| "overlord mcp-auth status".to_owned(),
            |quoted| format!("overlord mcp-auth login {quoted}"),
        ),
        _ => "overlord mcp-auth status".to_owned(),
    };
    let list = names.iter().map(|name| title(name)).collect::<Vec<_>>();
    format!("Run `{cmd}`{LOG_IN_AGAIN}{}", list.join(", "))
}

/// The titled names an open alert's why lists, as [`expired_why`] wrote them.
fn listed_in(why: &str) -> Vec<&str> {
    why.split_once(LOG_IN_AGAIN)
        .map_or_default(|(_, list)| list.split(", ").collect())
}

/// The host alert of the logins that expired. Only a server some role of some workspace starts with counts. A server
/// omp could not ask keeps its place in the alert already raised; with none expired the alert is cleared.
pub fn keep_login_alert(s: &Swarm, states: &[ServerState]) -> Result<(), overlord_core::Error> {
    let now = s.now();
    let db = s.db();
    let configured: Vec<String> = states.iter().map(|state| state.name.clone()).collect();
    let mut used = BTreeSet::new();
    for workspace in list_workspaces(&db)? {
        used.extend(role_used_servers(&db, &workspace.key, &configured)?);
    }
    let held = host_alerts::get(&db, ALERT_KEY, now)?;
    let listed = held.as_ref().map_or_default(|alert| listed_in(&alert.why));
    let expired: Vec<&str> = states
        .iter()
        .filter(|state| used.contains(&state.name))
        .filter(|state| match state.state {
            LoginState::NeedsLogin => true,
            LoginState::Error => listed.contains(&title(&state.name).as_str()),
            _ => false,
        })
        .map(|state| state.name.as_str())
        .collect();
    let want = (!expired.is_empty()).then(|| (expired_title(&expired), expired_why(&expired)));
    host_alerts::keep(
        &db,
        ALERT_KEY,
        want.as_ref()
            .map(|(what, why)| (what.as_str(), why.as_str())),
        now,
    )
}

/// The `mcp-logins` pass; it remembers when it last asked omp.
#[derive(Debug)]
pub struct McpLoginsPass {
    exec: Arc<dyn Exec>,
    asked_at: Option<f64>,
}

impl McpLoginsPass {
    pub fn new(exec: Arc<dyn Exec>) -> McpLoginsPass {
        McpLoginsPass {
            exec,
            asked_at: None,
        }
    }
}

impl Pass for McpLoginsPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let now = s.now();
            let every = check_every(&s.env)?;
            if self.asked_at.is_some_and(|at| now - at < every) {
                return Ok(());
            }
            self.asked_at = Some(now);
            let states = probe(&s.env, self.exec.as_ref()).await;
            keep_login_alert(s, &states)
        })
    }
}

/// `mcp-auth.check-every-seconds` (`overlordd.json`), the wait between two rounds of asking omp about every server.
pub(crate) fn check_every(env: &Env) -> Result<f64, Error> {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of seconds, far below f64's exact range"
    )]
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::MCP_CHECK_EVERY,
        crate::config::daemon::MCP_CHECK_EVERY_DEFAULT,
    )? as f64;
    Ok(seconds)
}

/// `mcp-auth.reload-limit-seconds` (`overlordd.json`), the longest [`reload_sessions`] waits on one session's turn.
pub fn reload_limit(env: &Env) -> Result<Duration, Error> {
    let seconds = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::MCP_RELOAD_LIMIT,
        crate::config::daemon::MCP_RELOAD_LIMIT_DEFAULT,
    )?;
    Ok(Duration::from_secs(seconds.max(1).unsigned_abs()))
}

/// How often [`reload_sessions`] looks whether a busy session's turn has ended.
const RELOAD_POLL: Duration = Duration::from_secs(2);

/// Tell every running session `/mcp reload` once its turn ends (its `mcp.json` read again, its MCP servers connected
/// again with what omp holds now), each in a task of its own. `limit` is `mcp-auth.reload-limit-seconds`, the
/// workspace's window: a session busy past it is left as it is; a failure is a log line.
pub async fn reload_sessions(host: Arc<dyn SessionHost>, why: &str, limit: Duration) {
    let panes = match host.homes().await {
        Ok(homes) => homes.into_keys().collect::<Vec<_>>(),
        Err(e) => {
            tracing::info!(
                "overlordd: mcp reload after {why}: no sessions listed: {}",
                e.message()
            );
            return;
        }
    };
    for pane in panes {
        let host = Arc::clone(&host);
        let why = why.to_owned();
        tokio::spawn(async move {
            let started = Instant::now();
            loop {
                match host.status(&pane).await {
                    Ok(Some(p)) if p.session.is_some() => {
                        if p.status.as_deref() == Some("idle") {
                            break;
                        }
                    }
                    Ok(_) => return,
                    Err(e) => {
                        tracing::info!(
                            "overlordd: mcp reload of {pane} after {why}: {}",
                            e.message()
                        );
                        return;
                    }
                }
                if started.elapsed() >= limit {
                    tracing::info!(
                        "overlordd: mcp reload of {pane} after {why}: still busy, left as it is"
                    );
                    return;
                }
                tokio::time::sleep(RELOAD_POLL).await;
            }
            match host.prompt(&pane, "/mcp reload").await {
                Ok(()) => tracing::info!("overlordd: {pane} told /mcp reload after {why}"),
                Err(e) => tracing::info!(
                    "overlordd: mcp reload of {pane} after {why}: {}",
                    e.message()
                ),
            }
        });
    }
}
