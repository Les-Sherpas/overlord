//! What is known about every secret without opening one: the key's state, each stored
//! row, every name a consumer references (the refs file, overlord's registry), and who reads what. `overlord secret
//! list` and `config get`'s Secrets section both print this.

use std::collections::{BTreeMap, BTreeSet};

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::refs::{Via, read_refs};
use super::store::{EventKind, SecretStore, StoredRow};
use super::{OVERLORD_SECRETS, SCOUT_SOURCES, Scope, SecretRef, age};
use crate::config::daemon::daemon_setting;
use crate::config::row::{Applies, UsedBy, UsedVia};

/// Whether the key opens the stored secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KeyStanding {
    /// The newest stored secret opens with one of the file's identities, and the recipient is one of theirs.
    Ok,
    /// No file at the path.
    Missing,
    /// A file that holds no age identity.
    Empty,
    /// The newest stored secret opens with none of the file's identities, or the recipient is none of theirs.
    Mismatch,
}

impl std::fmt::Display for KeyStanding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            KeyStanding::Ok => "ok",
            KeyStanding::Missing => "missing",
            KeyStanding::Empty => "empty",
            KeyStanding::Mismatch => "mismatch",
        })
    }
}

/// The identity file, and whether one of its identities opens what is sealed to the recipient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyState {
    pub path: String,
    /// Empty when neither `backup.recipient` nor an identity names one: nothing can be sealed.
    pub recipient: String,
    /// `ok`, `missing` (no file), `empty` (a file holding no identity) or `mismatch`.
    pub state: KeyStanding,
}

/// One stored or referenced secret: everything known about it, never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretInfo {
    pub hint: Option<String>,
    pub last_read_ts: Option<i64>,
    pub name: String,
    pub rotated_by: Option<String>,
    pub rotated_ts: Option<i64>,
    pub scope: Scope,
    /// Servers given the whole scope (`name` `*` in the refs file); `secret list --json` leaves it out.
    #[serde(skip)]
    pub scope_wide: Vec<String>,
    pub set_ts: Option<i64>,
    /// False: referenced by a consumer, never set.
    pub stored: bool,
    pub used_by: Vec<UsedBy>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub key: KeyState,
    /// False: no refs file, so MCP consumers are unknown.
    pub refs: bool,
    /// `perso` before `work`, by name.
    pub secrets: Vec<SecretInfo>,
}

/// The key's state against `newest`, the most recently written stored secret (none when nothing is stored): `ok` when
/// it opens with the file's identities and the recipient is one of theirs. The trial open is what tells a key file
/// that names the recipient itself (recipient unset) from the key the stored secrets were sealed to. A malformed
/// overlordd.json (which names the recipient and the file) is refused.
pub fn key_state(env: &Env, newest: Option<&StoredRow>) -> Result<KeyState, Error> {
    let recipient = age::recipient_or_none(env)?;
    let (path, held) = age::identity_file(env, None)?;
    let state = match held {
        age::IdentityFile::Missing => KeyStanding::Missing,
        age::IdentityFile::Empty => KeyStanding::Empty,
        age::IdentityFile::Keys(keys) => {
            let holds_recipient = recipient.as_ref().is_some_and(|to| {
                keys.iter()
                    .any(|key| age::recipient_of(key).as_ref() == Some(to))
            });
            let opens_stored = newest.is_none_or(|row| age::open_with(&keys, &row.sealed).is_ok());
            if holds_recipient && opens_stored {
                KeyStanding::Ok
            } else {
                KeyStanding::Mismatch
            }
        }
    };
    Ok(KeyState {
        path: path.to_string_lossy().into_owned(),
        recipient: recipient.unwrap_or_default(),
        state,
    })
}

/// When a change reaches each kind of MCP consumer.
fn mcp_applies(via: Via) -> (Applies, &'static str) {
    match via {
        Via::Header => (
            Applies::Live,
            "next connect; a running session keeps the old value until it reconnects",
        ),
        Via::Env => (Applies::Live, "next server start"),
        Via::Oauth => (Applies::Restart, "next write of the agent dir's mcp.json"),
    }
}

/// The scout source a `SCOUT_<SOURCE>_…` secret belongs to, or none for any other secret.
fn source_of(name: &str) -> Option<&'static str> {
    SCOUT_SOURCES.into_iter().find(|source| {
        name.starts_with(&format!(
            "SCOUT_{}_",
            source.to_uppercase().replace('-', "_")
        ))
    })
}

/// Whether overlord's own reader of a secret runs now: the OTLP headers while telemetry export is on. The scout
/// sources' secrets and the ntfy token are Vigie's, never read here. Any other reader, or one whose state cannot be
/// read, counts as running.
fn reader_active(env: &Env) -> impl Fn(&SecretRef) -> bool {
    // An unreadable overlordd.json: whether telemetry runs is unknown, so its headers count as needed.
    let telemetry =
        daemon_setting(env, "OVERLORD_OTEL_ENABLED").map_or(true, |v| v.as_deref() == Some("on"));
    move |secret: &SecretRef| {
        if secret.name == OVERLORD_SECRETS.ntfy_token.name {
            return false;
        }
        if secret.name == OVERLORD_SECRETS.otel_headers.name {
            return telemetry;
        }
        source_of(secret.name).is_none()
    }
}

/// Every stored or referenced secret, `perso` before `work`, by name.
pub fn inventory(db: &Db, env: &Env) -> Result<Inventory, Error> {
    let refs = read_refs(env);
    let mut used: BTreeMap<(Scope, String), Vec<UsedBy>> = BTreeMap::new();
    for r in refs.iter().flatten().filter(|r| r.name != "*") {
        let (applies, note) = mcp_applies(r.via);
        used.entry((r.scope, r.name.clone()))
            .or_default()
            .push(UsedBy {
                active: true,
                applies,
                consumer: r.server.clone(),
                note: note.to_owned(),
                via: match r.via {
                    Via::Header => UsedVia::Header,
                    Via::Env => UsedVia::Env,
                    Via::Oauth => UsedVia::Oauth,
                },
            });
    }
    let active = reader_active(env);
    for secret in OVERLORD_SECRETS.all() {
        for consumer in secret.consumers {
            used.entry((secret.scope, secret.name.to_owned()))
                .or_default()
                .push(UsedBy {
                    active: active(secret),
                    applies: secret.applies,
                    consumer: (*consumer).to_owned(),
                    note: secret.note.to_owned(),
                    via: UsedVia::Overlord,
                });
        }
    }
    for (marketplace, secret) in crate::plugins::marketplace_token::all(db)? {
        used.entry((secret.scope, secret.name))
            .or_default()
            .push(UsedBy {
                active: true,
                applies: Applies::Live,
                consumer: format!("marketplace {marketplace}"),
                note: "the git token omp's clones of this plugin marketplace send to its https URL (add, refresh, \
                       install, upgrade from Settings), read at each one: the next sees a change"
                    .to_owned(),
                via: UsedVia::Overlord,
            });
    }
    let mut wide: BTreeMap<Scope, Vec<String>> = BTreeMap::new();
    for r in refs.iter().flatten().filter(|r| r.name == "*") {
        let servers = wide.entry(r.scope).or_default();
        if !servers.contains(&r.server) {
            servers.push(r.server.clone());
        }
    }
    let store = SecretStore::new(db, env);
    // Who last gave each stored value: the newest set, import or rotate event.
    let mut rotated_by: BTreeMap<(String, String), String> = BTreeMap::new();
    for e in store.events(None, None)? {
        if e.kind != EventKind::Delete {
            rotated_by.entry((e.scope, e.name)).or_insert(e.by);
        }
    }
    let rows: BTreeMap<(Scope, String), _> = store
        .stored(None)?
        .into_iter()
        .map(|row| ((row.scope, row.name.clone()), row))
        .collect();
    let names: BTreeSet<(Scope, String)> = rows.keys().chain(used.keys()).cloned().collect();
    // Scope then name, byte order: `perso` before `work`, as `SCOPES` orders them.
    let secrets = names
        .into_iter()
        .map(|(scope, name)| {
            let row = rows.get(&(scope, name.clone()));
            SecretInfo {
                hint: row.and_then(|r| r.hint.clone()),
                last_read_ts: row.and_then(|r| r.last_read_ts),
                rotated_by: row.and_then(|_| {
                    rotated_by
                        .get(&(scope.name().to_owned(), name.clone()))
                        .cloned()
                }),
                rotated_ts: row.map(|r| r.rotated_ts),
                scope,
                scope_wide: wide.get(&scope).cloned().unwrap_or_default(),
                set_ts: row.map(|r| r.set_ts),
                stored: row.is_some(),
                used_by: used.remove(&(scope, name.clone())).unwrap_or_default(),
                name,
            }
        })
        .collect();
    Ok(Inventory {
        key: key_state(env, rows.values().max_by_key(|row| row.rotated_ts))?,
        refs: refs.is_some(),
        secrets,
    })
}
