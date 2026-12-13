//! Mimic's control API: proxyd's loopback listener on the host Mimic runs on, serving `/status` (the usage bar's figures
//! and its accounts' last usage errors) and `/requests` (the 429 watch's log). [`super::reads`] reads them here when
//! `control.json` is on this host, else on the gateway.
//! Its port and bearer token are in `control.json` in Mimic's state directory, which the omp status line reads too. The
//! token is read afresh at each call and never leaves overlordd: no route, log line or error carries it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::{HttpClient, Reply};
use serde_json::Value;

use super::error::MimicError;
use super::gateway::{bearer_json, bearer_send};

/// Where Mimic writes its control API's port and token: its state directory's `control.json`.
pub fn control_file(env: &Env) -> PathBuf {
    env.home()
        .join("Library/Application Support/SherpasProxy/control.json")
}

/// Mimic's control API on `127.0.0.1`, with its token. `Debug` leaves the token out.
#[derive(Clone)]
pub struct Control {
    url: String,
    token: String,
    http: HttpClient,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Control {
    /// The control API `control.json` names: [`MimicError::NoControl`] when the file is absent (no Mimic on this host);
    /// [`MimicError::Unreachable`] when it is not Mimic's JSON, its port is 0 (the listener not bound yet) or its token is
    /// empty.
    pub fn of(env: &Env) -> Result<Control, MimicError> {
        let path = control_file(env);
        let (url, token) = read(&path)?;
        let http = HttpClient::new(env).map_err(|e| MimicError::Config(e.message().to_owned()))?;
        Ok(Control { url, token, http })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// `method {url}{path}` with the token and `body` as JSON, its reply whatever the status: only the transport fails
    /// it.
    pub async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Reply, MimicError> {
        bearer_send(
            &self.http,
            &self.url,
            &self.token,
            (method, path),
            body,
            timeout,
        )
        .await
    }

    /// `GET {url}{path}` with the token, its body as JSON. A refused token is no gateway key to set again: it says
    /// `control.json`'s token was refused.
    pub async fn get_json(&self, path: &str, timeout: Duration) -> Result<Value, MimicError> {
        bearer_json(&self.http, &self.url, &self.token, path, timeout)
            .await
            .map_err(|e| match e {
                MimicError::Status {
                    url,
                    status: status @ (401 | 403),
                    ..
                } => refused_token(url, status),
                e => e,
            })
    }
}

/// The control API refused `control.json`'s token with `status`.
pub(super) fn refused_token(url: String, status: u16) -> MimicError {
    MimicError::Unreachable {
        url,
        why: format!("its control API refused the token in control.json ({status})"),
    }
}

/// `control.json` at `path`: `http://127.0.0.1:<port>` and the token.
fn read(path: &Path) -> Result<(String, String), MimicError> {
    let unusable = |why: &str| MimicError::Unreachable {
        url: path.display().to_string(),
        why: why.to_owned(),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(MimicError::NoControl {
                path: path.display().to_string(),
            });
        }
        Err(e) => return Err(unusable(&e.to_string())),
    };
    let parsed: Value = serde_json::from_str(&text).map_err(|_| unusable("not JSON"))?;
    let port = parsed
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .ok_or_else(|| unusable("no port"))?;
    if port == 0 {
        return Err(unusable("its listener is not bound yet (port 0)"));
    }
    let token = parsed
        .get("token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| unusable("no token"))?;
    Ok((format!("http://127.0.0.1:{port}"), token.to_owned()))
}
