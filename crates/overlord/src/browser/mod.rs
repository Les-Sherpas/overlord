//! The server's Chrome (`docs/specs/2026-12-15-server-chrome.md`): `host` runs it (`overlord __browser-host`, under its
//! own Unix user), `gateway` is overlordd's one client of its socket and `http` the loopback endpoint each session's omp
//! attaches to, `mux` the confinement between them. This file holds what the three share: the host settings, a
//! session's proof, the role allowance and the `--config` overlay that points a session's omp at its endpoint.

pub mod gateway;
pub mod host;
pub mod http;
pub mod mux;

use std::path::PathBuf;

use aws_lc_rs::hmac;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use crate::atomic_file::write_if_changed;
use crate::config::daemon::daemon_setting;
use crate::config::stored::stored_value;
use crate::digest::hex;
use crate::omp::omp_dir;
use crate::profile::Profile;
use crate::secret_file::ensure_secret;
use crate::session_access::access_profile;
use crate::swarm::panes::key_slug;
use overlord_db::Db;

/// `browser.socket`'s environment name: the browser host's socket; unset, there is no server browser.
pub const SOCKET_SETTING: &str = "OVERLORD_BROWSER_SOCKET";
pub const SOCKET_ROW: &str = "browser.socket";
/// `browser.port`'s environment name: the loopback port sessions' omp attaches to.
pub const PORT_SETTING: &str = "OVERLORD_BROWSER_PORT";
pub const PORT_ROW: &str = "browser.port";
pub const PORT_DEFAULT: u16 = 7385;

/// Where the server browser is, as the host's settings name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub socket: PathBuf,
    pub port: u16,
}

/// The server browser's settings; none while `browser.socket` is unset.
pub fn config(env: &Env) -> Result<Option<Config>, Error> {
    let Some(socket) = daemon_setting(env, SOCKET_SETTING)? else {
        return Ok(None);
    };
    Ok(Some(Config {
        socket: PathBuf::from(socket),
        port: port(env)?,
    }))
}

/// `browser.port`, else [`PORT_DEFAULT`].
pub fn port(env: &Env) -> Result<u16, Error> {
    match daemon_setting(env, PORT_SETTING)? {
        None => Ok(PORT_DEFAULT),
        Some(v) => check_port(&v),
    }
}

/// A port a session's omp can attach to: 1024 to 65535.
pub fn check_port(v: &str) -> Result<u16, Error> {
    v.parse::<u16>().ok().filter(|p| *p >= 1024).ok_or_else(|| {
        Error::refused(format!(
            "browser.port takes a port from 1024 to 65535; not {v:?}"
        ))
    })
}

/// A socket path the host and overlordd agree on: absolute.
pub fn check_socket(v: &str) -> Result<(), Error> {
    if v.starts_with('/') && !v.contains('\0') {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "browser.socket takes an absolute path; not {v:?}"
        )))
    }
}

// ── The proof a session's omp presents ──────────────────────────────────────────────────────────────────────────

fn hmac_key(key: &str) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes())
}

fn proof_input(workspace: &str, session: &str) -> String {
    format!("{workspace}\n{session}")
}

/// The key the server browser's session proofs are signed with: 0600, minted on first use.
pub fn ensure_browser_key(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.browser_key_file())
}

/// The proof of `session` of `workspace` under `key` (`<state>/browser-key`): lowercase hex HMAC-SHA256.
pub fn proof(key: &str, workspace: &str, session: &str) -> String {
    hex(hmac::sign(&hmac_key(key), proof_input(workspace, session).as_bytes()).as_ref())
}

/// Whether `given` is `session`'s proof, compared in constant time.
pub fn proof_holds(key: &str, workspace: &str, session: &str, given: &str) -> bool {
    let Some(tag) = unhex(given) else {
        return false;
    };
    hmac::verify(
        &hmac_key(key),
        proof_input(workspace, session).as_bytes(),
        &tag,
    )
    .is_ok()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The endpoint `session`'s omp attaches to (`browser.cdpUrl`).
pub fn cdp_url(port: u16, session: &str, proof: &str) -> String {
    format!("http://127.0.0.1:{port}/s/{session}/{proof}")
}

// ── The role allowance ──────────────────────────────────────────────────────────────────────────────────────────

/// The stored setting that turns the server browser on for the sessions of `profile`.
pub const fn setting_id(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead => "sessions.browser.lead",
        Profile::Worker => "sessions.browser.worker",
        Profile::Documentalist => "sessions.browser.documentalist",
        Profile::Reviewer => "sessions.browser.reviewer",
        Profile::Orchestrator => "sessions.browser.orchestrator",
        Profile::Sweeper => "sessions.browser.sweeper",
    }
}

/// What `sessions.browser.<profile>` holds while nothing is stored: on for those that drive pages for the user (the main
/// session, workers, documentalists), off for those that read code and call verbs.
pub const fn default_for(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead | Profile::Worker | Profile::Documentalist => "on",
        Profile::Reviewer | Profile::Orchestrator | Profile::Sweeper => "off",
    }
}

/// Whether `workspace`'s settings give a session of `profile` the server browser.
pub fn allowed(db: &Db, workspace: &str, profile: Profile) -> Result<bool, Error> {
    Ok(stored_value(db, workspace, setting_id(profile))? == "on")
}

// ── The session's overlay ───────────────────────────────────────────────────────────────────────────────────────

/// The overlay text pointing a session's omp at `url`.
fn overlay_text(url: &str) -> String {
    format!(
        "browser:\n  cdpUrl: {}\n",
        serde_json::Value::String(url.to_owned())
    )
}

/// The `--config` overlay that makes the server browser `session`'s default browser, written 0600 for it; none while no
/// server browser is configured or the role's allowance is off.
pub fn overlay_for_session(
    db: &Db,
    env: &Env,
    workspace: &str,
    session: &str,
    main: bool,
    profile: Option<Profile>,
) -> Result<Option<PathBuf>, Error> {
    let Some(config) = config(env)? else {
        return Ok(None);
    };
    if !allowed(db, workspace, access_profile(main, profile))? {
        return Ok(None);
    }
    let key = ensure_browser_key(&StateDir::resolve(env)?)?;
    let url = cdp_url(config.port, session, &proof(&key, workspace, session));
    let safe: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = omp_dir(env).join(format!("config-browser-{}-{safe}.yml", key_slug(workspace)));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_if_changed(&path, overlay_text(&url).as_bytes(), Some(0o600))?;
    Ok(Some(path))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_proof_holds_for_its_own_session_and_workspace_only() {
        let p = proof("key", "/w", "Ann-1");
        assert!(proof_holds("key", "/w", "Ann-1", &p));
        assert!(!proof_holds("key", "/w", "Ann-2", &p));
        assert!(!proof_holds("key", "/x", "Ann-1", &p));
        assert!(!proof_holds("other", "/w", "Ann-1", &p));
        assert!(!proof_holds("key", "/w", "Ann-1", "zz"));
        assert!(!proof_holds("key", "/w", "Ann-1", ""));
    }

    #[test]
    fn the_overlay_names_the_endpoint_with_the_session_and_its_proof() {
        let url = cdp_url(7385, "Ann-1", "abc");
        assert_eq!(url, "http://127.0.0.1:7385/s/Ann-1/abc");
        assert_eq!(
            overlay_text(&url),
            "browser:\n  cdpUrl: \"http://127.0.0.1:7385/s/Ann-1/abc\"\n"
        );
    }

    #[test]
    fn ports_below_1024_and_relative_sockets_are_refused() {
        assert!(check_port("80").is_err());
        assert!(check_port("x").is_err());
        assert_eq!(check_port("7385").unwrap(), 7385);
        assert!(check_socket("run/x.sock").is_err());
        assert!(check_socket("/run/x.sock").is_ok());
    }
}
