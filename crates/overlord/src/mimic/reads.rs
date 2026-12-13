//! Where overlordd reaches Mimic's control routes. Its reads, `/status` (the usage bar's figures and its accounts' last
//! usage errors) and `/requests` (the 429 watch's log): its control API when Mimic's `control.json` is on this host
//! (loopback, the control token), else its gateway at `mimic.url` with the gateway key, which Mimic 1.7.0 and later serve
//! those two reads on. The pool's writes ([`super::accounts`]) go to the same API: the control API at its root, a hub's
//! network router under `/control` ([`Reads::control_prefix`]). An overlordd on another host than Mimic, or in a
//! container, reaches them through the gateway.

use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::Reply;
use serde_json::Value;

use super::control::{Control, refused_token};
use super::error::MimicError;
use super::gateway::Gateway;

/// The Mimic API the two reads go to. `Debug` names the address, never the token or the key.
#[derive(Debug, Clone)]
pub enum Reads {
    /// The control API `control.json` names, on this host.
    Control(Control),
    /// The gateway at `mimic.url`, with the gateway key.
    Gateway(Gateway),
}

impl Reads {
    /// The control API when `control.json` is here; with no `control.json`, the gateway, or
    /// [`MimicError::NotConfigured`] while `mimic.url` or the key is unset. A `control.json` that is here but unusable
    /// (port 0, no token, not JSON) is that error, not a fall back to the gateway: Mimic is on this host, not ready.
    pub fn of(env: &Env) -> Result<Reads, MimicError> {
        match Control::of(env) {
            Ok(control) => Ok(Reads::Control(control)),
            Err(MimicError::NoControl { .. }) => Gateway::of(env).map(Reads::Gateway),
            Err(e) => Err(e),
        }
    }

    /// The chosen API's address.
    pub fn url(&self) -> &str {
        match self {
            Reads::Control(control) => control.url(),
            Reads::Gateway(gateway) => gateway.url(),
        }
    }

    /// Where the pool's control routes (proxyd's `hub_routes`) are on the chosen API: the control API serves them at
    /// its root, a hub's network router under `/control`, behind an instance key.
    pub fn control_prefix(&self) -> &'static str {
        match self {
            Reads::Control(_) => "",
            Reads::Gateway(_) => "/control",
        }
    }

    /// `method {url}{path}` on the chosen API with `body` as JSON, its reply whatever the status.
    pub async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Reply, MimicError> {
        match self {
            Reads::Control(control) => control.send(method, path, body, timeout).await,
            Reads::Gateway(gateway) => gateway.send(method, path, body, timeout).await,
        }
    }

    /// What a 401 or 403 of the chosen API means: `control.json`'s token refused, or the gateway key, to set again.
    pub fn refused(&self, status: u16) -> MimicError {
        match self {
            Reads::Control(control) => refused_token(control.url().to_owned(), status),
            Reads::Gateway(gateway) => MimicError::Status {
                url: gateway.url().to_owned(),
                status,
                text: format!("{status} authentication_error: the key was refused"),
            },
        }
    }

    /// `GET {url}{path}` on the chosen API, its body as JSON. A Mimic older than 1.7.0 answers 404 on the gateway.
    pub async fn get_json(&self, path: &str, timeout: Duration) -> Result<Value, MimicError> {
        match self {
            Reads::Control(control) => control.get_json(path, timeout).await,
            Reads::Gateway(gateway) => gateway.get_json(path, timeout).await,
        }
    }
}
