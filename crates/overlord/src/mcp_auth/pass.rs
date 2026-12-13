//! The boot loop's `mcp-logins` pass: every `mcp-auth.check-every-seconds`, each HTTP server of `mcp.json` is asked of omp
//! ([`probe`]). omp renews an expiring token when it connects, so a token never lapses between two sessions; a server omp
//! is refused at for want of a login, and some role of a workspace starts with, is listed in that workspace's one Keep in
//! mind note ("Apify, Slack logins expired: Log in again", medium), rewritten as the set changes and marked done once the
//! set is empty. A server omp could not ask (an error) keeps its place in the note it has.
//!
//! [`reload_sessions`] is what a completed login runs: every running session told `/mcp reload` once its turn ends, so
//! a server it mounted without a token (disconnected, no tools) connects with the new one. Both clocks it runs on
//! (`mcp-auth.check-every-seconds`, `mcp-auth.reload-limit-seconds`) are host-wide settings.

use std::sync::Arc;
use std::time::{Duration, Instant};

use overlord_core::exec::Exec;
use overlord_core::levels::Level;
use overlord_core::{Env, Error};

use super::probe::{LoginState, ServerState, probe};
use crate::daemon::boot::Pass;
use crate::pins::{PinInput, Store as Pins};
use crate::rpc::backend::BoxFuture;
use crate::session_access::role_used_servers;
use crate::session_host::SessionHost;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// The one pin of a workspace's expired logins.
const PIN_SOURCE: &str = "mcp-logins";
/// The source prefix of the per-server pins an older overlordd held: closed wherever found.
const LEGACY_PIN_PREFIX: &str = "mcp-login:";

/// What the body of the pin of expired logins opens with, before the server names.
const LOG_IN_AGAIN: &str = "Log in again: ";

fn title(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map_or_default(|first| first.to_uppercase().chain(chars).collect())
}

/// The title of the pin of the expired logins of `names`: `Slack login expired`, `2 MCP logins expired`. Short whatever
/// the number of servers, so no cut of it can lose a name.
pub fn expired_title(names: &[&str]) -> String {
    match names {
        [name] => format!("{} login expired", title(name)),
        _ => format!("{} MCP logins expired", names.len()),
    }
}

/// The body of that pin, which holds the server names: `Log in again: Apify, Slack`.
pub fn expired_body(names: &[&str]) -> String {
    let list = names.iter().map(|name| title(name)).collect::<Vec<_>>();
    format!("{LOG_IN_AGAIN}{}", list.join(", "))
}

/// The titled names an open pin's body lists, as [`expired_body`] wrote them.
fn listed_in(body: &str) -> Vec<&str> {
    body.strip_prefix(LOG_IN_AGAIN)
        .map_or_default(|list| list.split(", ").collect())
}

fn expired_pin(names: &[&str]) -> PinInput {
    let cmd = match names {
        [name] => shlex::try_quote(name)
            .ok()
            .map(|quoted| format!("overlord mcp-auth login {quoted}")),
        _ => Some("overlord mcp-auth status".to_owned()),
    };
    PinInput {
        title: expired_title(names),
        text: expired_body(names),
        links: Vec::new(),
        cmd,
        level: Level::Medium,
        until: None,
        expires_in: None,
        doc: None,
    }
}

/// Each workspace's one pin of the logins that expired, held at [`Level::Medium`]: an optional server's login is not
/// urgent, and omp says nothing about a session blocked on one. Only a server some role of the workspace starts with
/// counts. A server omp could not ask keeps its place in the pin it already has; with none expired the pin is marked
/// done. The pin is rewritten in place as the set changes and left alone while it does not. The per-server pins an
/// older overlordd held are marked done.
pub fn keep_login_pins(s: &Swarm, states: &[ServerState]) -> Result<(), overlord_core::Error> {
    let now = s.now();
    let db = s.db();
    let configured: Vec<String> = states.iter().map(|state| state.name.clone()).collect();
    for workspace in list_workspaces(&db)? {
        let pins = Pins::new(&db, &workspace.key);
        let used = role_used_servers(&db, &workspace.key, &configured)?;
        let open = pins.list(false)?;
        let held = open
            .iter()
            .find(|pin| pin.source.as_deref() == Some(PIN_SOURCE))
            .map_or_default(|pin| listed_in(&pin.text));
        let expired: Vec<&str> = states
            .iter()
            .filter(|state| used.contains(&state.name))
            .filter(|state| match state.state {
                LoginState::NeedsLogin => true,
                LoginState::Error => held.contains(&title(&state.name).as_str()),
                _ => false,
            })
            .map(|state| state.name.as_str())
            .collect();
        let want = (!expired.is_empty()).then(|| expired_pin(&expired));
        pins.keep_source_pin(PIN_SOURCE, now, want.as_ref())?;
        for pin in &open {
            if let Some(source) = pin
                .source
                .as_deref()
                .filter(|source| source.starts_with(LEGACY_PIN_PREFIX))
            {
                pins.keep_source_pin(source, now, None)?;
            }
        }
    }
    Ok(())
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
            keep_login_pins(s, &states)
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

#[cfg(test)]
mod tests {
    use super::{expired_body, expired_title, listed_in};

    #[test]
    fn the_note_names_each_server_capitalised_and_is_read_back_by_its_names() {
        assert_eq!(expired_title(&["slack"]), "Slack login expired");
        assert_eq!(
            expired_title(&["apify", "stripe-athome"]),
            "2 MCP logins expired"
        );
        let body = expired_body(&["apify", "stripe-athome"]);
        assert_eq!(body, "Log in again: Apify, Stripe-athome");
        assert_eq!(listed_in(&body), ["Apify", "Stripe-athome"]);
        assert_eq!(listed_in("something else"), Vec::<&str>::new());
    }

    #[test]
    fn many_expired_logins_keep_a_short_title_and_every_name_in_the_body() {
        let names: Vec<String> = (0..12).map(|i| format!("server-number-{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let body = expired_body(&names);
        assert!(body.len() > 80, "{body}");
        assert!(expired_title(&names).len() <= 80);
        assert_eq!(listed_in(&body).len(), 12);
        assert_eq!(listed_in(&body).last(), Some(&"Server-number-11"));
    }
}
