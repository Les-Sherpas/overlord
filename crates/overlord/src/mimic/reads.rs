//! Where overlordd reads Mimic's `/status` (the usage bar's figures and its accounts' last usage errors) and `/requests`
//! (the 429 watch's log): its control API when Mimic's `control.json` is on this host (loopback, the control token),
//! else its gateway at `mimic.url` with the gateway key, which Mimic 1.7.0 and later serve those two reads on. An
//! overlordd on another host than Mimic, or in a container, reaches them through the gateway.

use std::time::Duration;

use overlord_core::Env;
use serde_json::Value;

use super::control::Control;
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

    /// `GET {url}{path}` on the chosen API, its body as JSON. A Mimic older than 1.7.0 answers 404 on the gateway.
    pub async fn get_json(&self, path: &str, timeout: Duration) -> Result<Value, MimicError> {
        match self {
            Reads::Control(control) => control.get_json(path, timeout).await,
            Reads::Gateway(gateway) => gateway.get_json(path, timeout).await,
        }
    }
}
