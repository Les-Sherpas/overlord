//! The host's secrets, each sealed with age in `state.db` (`store`), the
//! key pair that seals and opens them (`age`), what is known about each without opening it (`inventory`, `refs`),
//! and the registry of the secrets overlord itself reads ([`OVERLORD_SECRETS`]), the only handles [`read_secret`]
//! takes. `!cmd` values resolve through [`command_value`].

pub mod age;
pub mod inventory;
pub mod refs;
pub mod self_service;
pub mod store;

use std::time::Duration;

use overlord_core::exec::Call;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error, Exec};
use overlord_db::Db;
use serde::{Deserialize, Serialize};

use crate::config::row::Applies;

pub use store::{CannotOpen, PutKind, PutOutcome, SecretStore, StoredRow};

/// The two lists a `${VAR}` comes from, `perso` first.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Perso,
    Work,
}

impl Scope {
    /// `SCOPES`, in order.
    pub const ALL: [Scope; 2] = [Scope::Perso, Scope::Work];

    pub const fn name(self) -> &'static str {
        match self {
            Scope::Perso => "perso",
            Scope::Work => "work",
        }
    }

    pub fn parse(text: &str) -> Option<Scope> {
        Scope::ALL.into_iter().find(|scope| scope.name() == text)
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One secret overlord reads itself: where it lives, who reads it and when a change reaches them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretRef {
    pub scope: Scope,
    pub name: &'static str,
    pub consumers: &'static [&'static str],
    pub applies: Applies,
    pub note: &'static str,
}

const PER_CALL: &str = "read at each use: the next one sees a change";

const SCOUT_READERS: &[&str] = &["scout", "todo replies"];

const fn per_call(name: &'static str, consumers: &'static [&'static str]) -> SecretRef {
    SecretRef {
        scope: Scope::Perso,
        name,
        consumers,
        applies: Applies::Live,
        note: PER_CALL,
    }
}

/// The registry's handles (`OVERLORD_SECRETS`): the one list `config get` reports overlord's own consumers from.
#[derive(Debug, Clone, Copy)]
pub struct OverlordSecrets {
    pub slack_user_token: SecretRef,
    pub ntfy_token: SecretRef,
    pub otel_headers: SecretRef,
    pub woodpecker_token: SecretRef,
    pub posthog_token: SecretRef,
}

impl OverlordSecrets {
    /// Every handle, in the registry's order.
    pub const fn all(&self) -> [&SecretRef; 5] {
        [
            &self.slack_user_token,
            &self.ntfy_token,
            &self.otel_headers,
            &self.woodpecker_token,
            &self.posthog_token,
        ]
    }
}

pub const OVERLORD_SECRETS: OverlordSecrets = OverlordSecrets {
    slack_user_token: per_call("SCOUT_SLACK_USER_TOKEN", SCOUT_READERS),
    ntfy_token: per_call("NTFY_TOKEN", &["ntfy"]),
    otel_headers: SecretRef {
        scope: Scope::Perso,
        name: "OTEL_EXPORTER_OTLP_HEADERS",
        consumers: &["overlordd telemetry"],
        applies: Applies::Restart,
        note: "the OTLP exporters' headers (k=v,k=v), read once at overlordd's start: restart overlordd",
    },
    woodpecker_token: SecretRef {
        scope: Scope::Perso,
        name: "WOODPECKER_TOKEN",
        consumers: &["ci-main", "merge slots"],
        applies: Applies::Live,
        note: "a Woodpecker personal token (Woodpecker's user settings → CLI & API), read when main's head or a merge \
               slot's pull request head is red: reading the failed steps' logs needs read access to the watched \
               repository and to the slots' repositories, restarting main's pipeline once needs push. A personal \
               token acts as its whole user on every repository that user sees, so the clean choice is a dedicated \
               Woodpecker user (a bot account of the forge) given access to these repositories only",
    },
    posthog_token: SecretRef {
        scope: Scope::Perso,
        name: "POSTHOG_PROJECT_TOKEN",
        consumers: &["overlordd MCP analytics"],
        applies: Applies::Restart,
        note: "the EU PostHog project token (`phc_…`) `/api/mcp`'s tool calls are sent to as `$mcp_tool_call` events, \
               read once at overlordd's start: restart overlordd. Unset: nothing is sent",
    },
};

/// The scout sources (TS's tracker `SOURCES`, layer 14's), whose `SCOUT_<SOURCE>_…` secrets a scout of
/// that source reads.
pub const SCOUT_SOURCES: [&str; 5] = ["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"];

/// One registry secret's value for overlord's own readers, on a short connection of its own to the state dir's db,
/// the read stamped best effort. `None`: never set. A value that cannot be opened is `Skipped`, naming it.
pub fn read_secret(env: &Env, secret: &SecretRef, now: f64) -> Result<Option<String>, Error> {
    let db = Db::open(&overlord_db::path_in(StateDir::resolve(env)?.path()), env)?;
    let store = SecretStore::new(&db, env);
    let Some(row) = store.stored_one(secret.scope, secret.name)? else {
        return Ok(None);
    };
    let value = store.open(&row).map_err(|e| {
        Error::Skipped(format!(
            "{}/{} cannot be opened: {}",
            secret.scope, secret.name, e.0
        ))
    })?;
    store.mark_read(secret.scope, secret.name, now);
    Ok(Some(value))
}

/// [`read_secret`] for a reader that cannot go on without it: never set is `Skipped` too, naming it.
pub fn require_secret(env: &Env, secret: &SecretRef, now: f64) -> Result<String, Error> {
    read_secret(env, secret, now)?
        .ok_or_else(|| Error::Skipped(format!("{}/{} not set", secret.scope, secret.name)))
}

/// How long a `!cmd` value's command may run.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// `!cmd` → the command's stdout, trimmed, resolved at call time the way the agent resolves an MCP header: with
/// `OVERLORD_EXE` set to `overlord_exe`, as omp has it, so a header command that names it runs here too;
/// anything else is the value itself. `what` names it in the refusal (`Skipped`), so a failing command says which one
/// died.
pub fn command_value(
    exec: &dyn Exec,
    value: &str,
    what: &str,
    overlord_exe: &str,
    timeout: Duration,
) -> Result<String, Error> {
    let Some(command) = value.strip_prefix('!') else {
        return Ok(value.to_owned());
    };
    let call = Call::new(["/bin/sh", "-c", command])
        .env_add(crate::omp::OVERLORD_EXE_VAR, overlord_exe)
        .timeout(timeout);
    let ran = exec.run(&call);
    let out = ran.out.trim();
    if ran.code != 0 || out.is_empty() {
        let err: String = ran.err.trim().chars().take(200).collect();
        return Err(Error::Skipped(format!("{what} command failed: {err}")));
    }
    Ok(out.to_owned())
}
