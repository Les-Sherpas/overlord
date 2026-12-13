//! Mimic's settings: its address (`mimic.url`, `OVERLORD_MIMIC_URL` in `overlordd.json`), its key (`<state>/mimic-key`,
//! mode 0600), and on a central the address enrolled nodes reach the same Mimic at (`mimic.node_url`,
//! `OVERLORD_MIMIC_NODE_URL`, [`node_url`]), when that is not `mimic.url`.

use std::path::PathBuf;

use overlord_core::json::repr;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use super::error::MimicError;
use crate::config::daemon::{daemon_setting, write_private};
use crate::config::row::{Applies, Control, Section, Setting};

/// The name of Mimic's one provider in `models.yml` and in model refs (`mimic/auto`).
pub const PROVIDER: &str = "mimic";
/// The `overlordd.json` key of the address.
pub const URL_SETTING: &str = "OVERLORD_MIMIC_URL";
/// The `overlordd.json` key of the address nodes reach Mimic at.
pub const NODE_URL_SETTING: &str = "OVERLORD_MIMIC_NODE_URL";
/// The settings rows.
pub const URL_ROW: &str = "mimic.url";
pub const KEY_ROW: &str = "mimic.key";
pub const NODE_URL_ROW: &str = "mimic.node_url";
/// What the setup form offers first.
pub const SETUP_DEFAULT_URL: &str = "http://localhost:8787";

/// Mimic as configured: where it answers and the key it takes.
#[derive(Clone, PartialEq, Eq)]
pub struct MimicConfig {
    pub url: String,
    pub key: String,
}

impl std::fmt::Debug for MimicConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MimicConfig")
            .field("url", &self.url)
            .field("key", &"…")
            .finish()
    }
}

/// `text` trimmed and without its trailing `/`, when it is an `http` or `https` address with no query, fragment, username
/// or password: the address is shown and logged as it is, so the key never rides in it.
pub fn normalize_url(text: &str) -> Result<String, Error> {
    normalize(URL_ROW, text)
}

/// [`normalize_url`] for `mimic.node_url`, its refusals naming that row.
pub fn normalize_node_url(text: &str) -> Result<String, Error> {
    normalize(NODE_URL_ROW, text)
}

fn normalize(row: &str, text: &str) -> Result<String, Error> {
    let url = text.trim().trim_end_matches('/');
    let refused = || {
        // What carries an `@` may carry credentials: it is not echoed.
        let given = if text.contains('@') {
            "that".to_owned()
        } else {
            repr(text)
        };
        Error::refused(format!(
            "{row} is the address Mimic answers on, http://localhost:8787 or https://<server>, not {given}"
        ))
    };
    let parsed = url::Url::parse(url).map_err(|_| refused())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::refused(format!(
            "{row} takes the address alone, with no username or password: put the key in the key field, not in the address"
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

/// `mimic.url` (`overlordd.json`, else `$OVERLORD_MIMIC_URL`), normalized; none when unset.
pub fn url(env: &Env) -> Result<Option<String>, Error> {
    match daemon_setting(env, URL_SETTING)? {
        Some(text) if !text.trim().is_empty() => normalize_url(&text).map(Some),
        _ => Ok(None),
    }
}

/// The address a node enrolled on this central reaches its Mimic at: `mimic.node_url` when set (a Mimic the central
/// reaches on its own host or network, `http://host.docker.internal:8787`, that nodes reach by its tailnet name), else
/// `mimic.url`; none when neither is set.
pub fn node_url(env: &Env) -> Result<Option<String>, Error> {
    match daemon_setting(env, NODE_URL_SETTING)? {
        Some(text) if !text.trim().is_empty() => normalize_node_url(&text).map(Some),
        _ => url(env),
    }
}

/// `<state>/mimic-key`.
pub fn key_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.mimic_key_file())
}

/// The key, trimmed; none when the file is absent or empty; an error when it cannot be read or does not hold a key
/// ([`checked_key`]): a hand-edited file is refused here, not sent as a `Bearer` header.
pub fn key(env: &Env) -> Result<Option<String>, Error> {
    let file = key_file(env)?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error::internal(format!(
                "the Mimic key cannot be read ({}): {e}",
                file.display()
            )));
        }
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    checked_key(&text).map(|k| Some(k.to_owned())).map_err(|e| {
        Error::refused(format!(
            "{} does not hold a Mimic key ({}): set the key again",
            file.display(),
            e.message()
        ))
    })
}

/// `key` trimmed, when it can be a key: 1 to 512 printable characters, no space.
pub fn checked_key(key: &str) -> Result<&str, Error> {
    let key = key.trim();
    if key.is_empty() || key.len() > 512 || key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Error::refused(
            "that is not a Mimic key: it is one word of at most 512 characters, as Mimic gave it",
        ));
    }
    Ok(key)
}

/// Keep `key` as `<state>/mimic-key`, 0600.
pub fn write_key(env: &Env, key: &str) -> Result<(), Error> {
    let key = checked_key(key)?;
    write_private(&key_file(env)?, format!("{key}\n").as_bytes())
}

/// Both, or what is missing. The key file is read only once `mimic.url` is set, so an overlord with no Mimic never opens
/// the state dir for it (a test environment without `OVERLORD_STATE_DIR` would be refused there, and `doctor --host`
/// or a one-shot must still say "not set up").
pub fn load(env: &Env) -> Result<MimicConfig, MimicError> {
    let cannot = |e: Error| MimicError::Config(e.message().to_owned());
    let Some(url) = url(env).map_err(cannot)? else {
        return Err(MimicError::NotConfigured { missing: URL_ROW });
    };
    let Some(key) = key(env).map_err(cannot)? else {
        return Err(MimicError::NotConfigured { missing: KEY_ROW });
    };
    Ok(MimicConfig { url, key })
}

/// The `mimic.key` row: set or not, never the value; written with `overlord config set --id mimic.key --stdin`.
pub fn key_row(env: &Env, project: &str) -> Result<Setting, Error> {
    let state = key(env);
    let argv: Vec<String> = [
        "config",
        "set",
        "--project",
        project,
        "--id",
        KEY_ROW,
        "--stdin",
    ]
    .map(str::to_owned)
    .to_vec();
    Ok(Setting {
        direct: true,
        note: match &state {
            Ok(Some(_)) => {
                "Set. Kept in the state directory, readable by this user only; omp reads it from there."
                    .to_owned()
            }
            Ok(None) => {
                "Not set: Mimic's key, as Mimic gave it. Without it no model call can be made."
                    .to_owned()
            }
            Err(e) => format!("Set, but not usable: {}", e.message()),
        },
        secret: true,
        source: key_file(env).map_or_else(|_| "unreadable".to_owned(), |p| p.display().to_string()),
        stdin_set: Some(argv),
        value: None,
        ..Setting::new(
            KEY_ROW,
            Section::Models,
            "Mimic key",
            Applies::Live,
            Control::Text {
                secret: true,
                mono: true,
            },
        )
    })
}
