//! The settings of the contract with Vigie: `vigie.enabled` (whether the to-dos are on: Vigie is their only store),
//! `vigie.url`, `vigie.home` (the workspace whose main session Vigie's notices go to), and the two keys,
//! `<state>/vigie-token` and `<state>/vigie-webhook-key` (0600, never shown), written from Settings as `mimic.key` is.

use std::path::PathBuf;

use overlord_core::json::repr;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;

use super::sign::WebhookKey;
use crate::config::daemon::{daemon_setting, write_private};
use crate::config::row::{Applies, Control, Section, Setting};
use crate::store::workspaces::host_workspace;
use crate::telemetry::config::check_switch;

/// The `overlordd.json` keys (and environment variables) of the three settings.
pub const ENABLED_SETTING: &str = "OVERLORD_VIGIE_ENABLED";
pub const URL_SETTING: &str = "OVERLORD_VIGIE_URL";
pub const HOME_SETTING: &str = "OVERLORD_VIGIE_HOME";

/// The settings rows.
pub const ENABLED_ROW: &str = "vigie.enabled";
pub const URL_ROW: &str = "vigie.url";
pub const HOME_ROW: &str = "vigie.home";
pub const TOKEN_ROW: &str = "vigie.token";
pub const WEBHOOK_KEY_ROW: &str = "vigie.webhook-key";

/// `vigie.enabled` (`overlordd.json`, else `$OVERLORD_VIGIE_ENABLED`), read on every call: off when unset. Every to-do
/// surface (panel, routes, verbs, tools, `dispatch --todo`) is hidden and refused while it is off.
pub fn enabled(env: &Env) -> Result<bool, Error> {
    match daemon_setting(env, ENABLED_SETTING)?
        .as_deref()
        .map(str::trim)
    {
        None | Some("" | "off") => Ok(false),
        Some("on") => Ok(true),
        Some(other) => Err(Error::refused(format!(
            "{ENABLED_ROW} is on or off, not {}",
            repr(other)
        ))),
    }
}

/// Refuses unless Vigie is on: the one gate every to-do surface (route, verb, tool, `dispatch --todo`, pass) goes through.
pub fn require_enabled(env: &Env) -> Result<(), Error> {
    if enabled(env)? {
        return Ok(());
    }
    Err(Error::refused(format!(
        "to-dos are off: Vigie holds them, and {ENABLED_ROW} is off. Turn it on in Settings, Integrations, with {URL_ROW} and {TOKEN_ROW} set"
    )))
}

/// `text` trimmed and without its trailing `/`, when it is an `http` or `https` address with no query, fragment,
/// username or password: the address is shown and logged as it is, so the token never rides in it.
pub fn normalize_url(text: &str) -> Result<String, Error> {
    let url = text.trim().trim_end_matches('/');
    let refused = || {
        // What carries an `@` may carry credentials: it is not echoed.
        let given = if text.contains('@') {
            "that".to_owned()
        } else {
            repr(text)
        };
        Error::refused(format!(
            "{URL_ROW} is the address Vigie answers on, http://localhost:7381 or https://<server>, not {given}"
        ))
    };
    let parsed = url::Url::parse(url).map_err(|_| refused())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::refused(format!(
            "{URL_ROW} takes the address alone, with no username or password: put the token in the token field, not in the address"
        )));
    }
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(refused());
    }
    Ok(url.to_owned())
}

/// `vigie.url` (`overlordd.json`, else `$OVERLORD_VIGIE_URL`), normalized; none when unset.
pub fn url(env: &Env) -> Result<Option<String>, Error> {
    match daemon_setting(env, URL_SETTING)? {
        Some(text) if !text.trim().is_empty() => normalize_url(&text).map(Some),
        _ => Ok(None),
    }
}

/// `vigie.home` as set (`overlordd.json`, else `$OVERLORD_VIGIE_HOME`); empty when unset.
pub fn home_setting(env: &Env) -> Result<String, Error> {
    Ok(daemon_setting(env, HOME_SETTING)?
        .map(|home| home.trim().to_owned())
        .filter(|home| !home.is_empty())
        .unwrap_or_default())
}

/// The workspace whose main session Vigie's notices go to: `vigie.home`, else the host's oldest workspace
/// (`host_workspace`); empty when the host has none.
pub fn home(db: &Db, env: &Env) -> Result<String, Error> {
    let set = home_setting(env)?;
    if !set.is_empty() {
        return Ok(set);
    }
    host_workspace(db, env, HOME_SETTING)
}

/// What `vigie.home` must be: an absolute workspace key, or empty for none.
pub fn check_home(home: &str) -> Result<(), Error> {
    if home.is_empty() || (home.starts_with('/') && !home.contains(char::is_whitespace)) {
        return Ok(());
    }
    Err(Error::refused(format!(
        "{HOME_ROW} is a workspace's key, an absolute path such as /path/to/workspace, not {}",
        repr(home)
    )))
}

/// `<state>/vigie-token`.
pub fn token_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.vigie_token_file())
}

/// `<state>/vigie-webhook-key`.
pub fn webhook_key_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.vigie_webhook_key_file())
}

/// `token` trimmed, when it can be a bearer token: 1 to 512 printable characters, no space.
pub fn checked_token(token: &str) -> Result<&str, Error> {
    let token = token.trim();
    if token.is_empty()
        || token.len() > 512
        || token.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Error::refused(
            "that is not a Vigie token: it is one word of at most 512 characters, as `vigie init` printed it",
        ));
    }
    Ok(token)
}

/// The text of a key file, trimmed; none when the file is absent or empty; an error when it cannot be read.
fn read_key_file(file: &std::path::Path, what: &str) -> Result<Option<String>, Error> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error::internal(format!(
                "the {what} cannot be read ({}): {e}",
                file.display()
            )));
        }
    };
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// The service token, trimmed; none when the file is absent or empty; an error when it cannot be read or does not hold
/// a token ([`checked_token`]): a hand-edited file is refused here, not sent as a `Bearer` header.
pub fn token(env: &Env) -> Result<Option<String>, Error> {
    let file = token_file(env)?;
    let Some(text) = read_key_file(&file, "Vigie token")? else {
        return Ok(None);
    };
    checked_token(&text)
        .map(|t| Some(t.to_owned()))
        .map_err(|e| {
            Error::refused(format!(
                "{} does not hold a Vigie token ({}): set the token again",
                file.display(),
                e.message()
            ))
        })
}

/// The webhook key; none when the file is absent or empty; an error when it cannot be read or is not 64 hex digits.
pub fn webhook_key(env: &Env) -> Result<Option<WebhookKey>, Error> {
    let file = webhook_key_file(env)?;
    let Some(text) = read_key_file(&file, "Vigie webhook key")? else {
        return Ok(None);
    };
    WebhookKey::parse(&text).map(Some).map_err(|e| {
        Error::refused(format!(
            "{} does not hold a Vigie webhook key ({}): set the key again",
            file.display(),
            e.message()
        ))
    })
}

/// Keep `token` as `<state>/vigie-token`, 0600.
pub fn write_token(env: &Env, token: &str) -> Result<(), Error> {
    let token = checked_token(token)?;
    write_private(&token_file(env)?, format!("{token}\n").as_bytes())
}

/// Keep `key` as `<state>/vigie-webhook-key`, 0600, once it parses as a key.
pub fn write_webhook_key(env: &Env, key: &str) -> Result<(), Error> {
    let key = key.trim();
    WebhookKey::parse(key)?;
    write_private(&webhook_key_file(env)?, format!("{key}\n").as_bytes())
}

/// `check` for the `vigie.enabled` daemon row.
pub fn check_enabled(v: &str) -> Result<(), Error> {
    check_switch(ENABLED_ROW, v)
}

fn key_argv(project: &str, id: &str) -> Vec<String> {
    ["config", "set", "--project", project, "--id", id, "--stdin"]
        .map(str::to_owned)
        .to_vec()
}

/// A secret file's row: set or not, never the value; written with `overlord config set --id <id> --stdin`.
fn secret_row(
    id: &str,
    label: &str,
    project: &str,
    file: Result<PathBuf, Error>,
    state: &Result<bool, Error>,
    unset_note: &str,
) -> Setting {
    Setting {
        direct: true,
        note: match state {
            Ok(true) => "Set. Kept in the state directory, readable by this user only.".to_owned(),
            Ok(false) => unset_note.to_owned(),
            Err(e) => format!("Set, but not usable: {}", e.message()),
        },
        secret: true,
        source: file.map_or_else(|_| "unreadable".to_owned(), |p| p.display().to_string()),
        stdin_set: Some(key_argv(project, id)),
        value: None,
        ..Setting::new(
            id,
            Section::Integrations,
            label,
            Applies::Live,
            Control::Text {
                secret: true,
                mono: true,
            },
        )
    }
}

/// The `vigie.token` row.
pub fn token_row(env: &Env, project: &str) -> Setting {
    secret_row(
        TOKEN_ROW,
        "Vigie token",
        project,
        token_file(env),
        &token(env).map(|t| t.is_some()),
        "Not set: the service token `vigie init` printed. Without it nothing reaches Vigie.",
    )
}

/// The `vigie.webhook-key` row.
pub fn webhook_key_row(env: &Env, project: &str) -> Setting {
    secret_row(
        WEBHOOK_KEY_ROW,
        "Vigie webhook key",
        project,
        webhook_key_file(env),
        &webhook_key(env).map(|k| k.is_some()),
        "Not set: the webhook key `vigie init` printed. Without it Vigie's webhooks are refused and no event is signed.",
    )
}
