//! MCP OAuth logins, which are omp's: its credential store (`agent.db`), its refresh when it connects a server, its
//! login flow. Overlord holds no token, and speaks to omp only through omp's typed RPC (`omp_mcp`). [`http_servers`]
//! reads the HTTP servers of `<agent dir>/mcp.json`; [`ask_omp`] says whether each connects, as omp says it;
//! [`McpLogins`] has omp run a login in the background ([`OmpLogin`]) and relays the redirect a browser on another
//! machine could not deliver; [`McpLoginsPass`] asks omp every [`pass::CHECK_EVERY_SECONDS`] seconds, so a token omp
//! renews never lapses between two sessions and a login that died raises the host alert `mcp-logins`; [`reload_sessions`] tells
//! running sessions `/mcp reload` once a login completed; [`McpProbes`] keeps omp's last answer on each server so
//! Settings never waits on omp. `/api/mcp-auth/*` and `overlord mcp-auth` are the surfaces.

mod config;
mod login;
mod omp_mcp;
mod pass;
mod probe;

pub use config::{
    HttpServer, McpOAuth, http_servers, mcp_config_file, sends_own_authorization,
    strip_legacy_token_headers,
};
pub use login::{
    LoginEnd, LoginRunner, LoginView, McpLogins, Redirect, RelayRefusal, StartedLogin,
};
#[cfg(test)]
pub(crate) use omp_mcp::omp_tested;
pub use omp_mcp::{OmpLogin, Probe, ask as ask_omp};
#[cfg(test)]
pub(crate) use pass::check_every;
pub use pass::{
    ALERT_KEY, McpLoginsPass, expired_title, expired_why, reload_limit, reload_sessions,
};
pub use probe::{
    Answer, FRESH_FOR, LoginState, McpProbes, PROBE_BOUND, ServerState, Standing, probe,
};

/// `clock`'s wall time in Unix milliseconds: the stamp logins and answers carry.
#[allow(
    clippy::cast_possible_truncation,
    clippy::as_conversions,
    reason = "Unix milliseconds fit an i64 for any wall time the clock returns"
)]
fn now_ms(clock: &dyn overlord_core::clock::Clock) -> i64 {
    (clock.now() * 1000.0) as i64
}
