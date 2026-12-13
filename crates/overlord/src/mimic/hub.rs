//! A Mimic hub's instance admin, as overlordd reaches it on the hub's network router (Mimic #197): `POST
//! /control/hub/instances {name}` mints an instance key (`201 {name, key}`, `409` for a name taken), `DELETE
//! /control/hub/instances/{name}` revokes one (`204`, `404 {error}` for a name the hub does not hold). The hub takes
//! these from an admin instance key only (`403` for any other instance key, `401` for a key it does not know):
//! overlordd's own Mimic key (`mimic.url` and `<state>/mimic-key`), minted on the hub with `proxyd hub instance add
//! <name> --admin`. A hub older than these routes answers them `404` with no body. A distributed Overlord's central
//! gives each node its own key this way ([`super::node_keys`], decision N6).

use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::{HttpClient, encode_uri_component};
use serde::Deserialize;

use super::config::{self, MimicConfig};
use super::error::MimicError;
use super::gateway::http_error;

/// How long one instance call may take.
pub const INSTANCE_TIMEOUT: Duration = Duration::from_secs(10);

/// The hub's instance routes, under its address.
const INSTANCES: &str = "/control/hub/instances";

/// What a remove found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// The instance was there; its key no longer works.
    Removed,
    /// The hub holds no instance of that name: nothing to revoke.
    Absent,
}

/// `201`'s body: the name and the key, shown once.
#[derive(Deserialize)]
struct Minted {
    name: String,
    key: String,
}

/// A refusal's body: `{"error": "…"}`.
#[derive(Deserialize)]
struct Refusal {
    error: String,
}

/// Mimic at `mimic.url`, driven with overlordd's key. `Debug` leaves the key out.
#[derive(Clone)]
pub struct HubAdmin {
    config: MimicConfig,
    http: HttpClient,
}

impl std::fmt::Debug for HubAdmin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubAdmin")
            .field("url", &self.config.url)
            .finish_non_exhaustive()
    }
}

impl HubAdmin {
    /// The hub `env` configures as overlordd's Mimic: [`MimicError::NotConfigured`] while `mimic.url` or the key is unset.
    pub fn of(env: &Env) -> Result<HubAdmin, MimicError> {
        let config = config::load(env)?;
        let http = HttpClient::new(env).map_err(|e| MimicError::Config(e.message().to_owned()))?;
        Ok(HubAdmin { config, http })
    }

    pub fn url(&self) -> &str {
        &self.config.url
    }

    /// A new instance `name` and its key. Refused as the hub refuses it (a name taken, a name it does not accept), and
    /// [`MimicError::NoInstanceAdmin`] or [`MimicError::NotAdmin`] when this Mimic cannot or will not mint keys for
    /// overlordd.
    pub async fn add(&self, name: &str) -> Result<String, MimicError> {
        let body = serde_json::json!({ "name": name }).to_string();
        let (status, text) = self.call("POST", INSTANCES, Some(body)).await?;
        if status != 201 {
            return Err(self.refusal(status, &text));
        }
        // A 201 carries the key, and a serde error quotes values: only where it failed is said.
        let minted: Minted = serde_json::from_str(&text).map_err(|e| MimicError::Unreachable {
            url: self.config.url.clone(),
            why: format!(
                "POST {INSTANCES} answered no instance (line {}, column {})",
                e.line(),
                e.column()
            ),
        })?;
        if minted.name != name {
            return Err(MimicError::Unreachable {
                url: self.config.url.clone(),
                why: format!(
                    "POST {INSTANCES} for instance {name:?} answered instance {:?}",
                    minted.name
                ),
            });
        }
        config::checked_key(&minted.key).map_err(|e| MimicError::Unreachable {
            url: self.config.url.clone(),
            why: format!("POST {INSTANCES} answered no key: {}", e.message()),
        })?;
        Ok(minted.key)
    }

    /// Revoke instance `name`: its key stops working at once. [`Removal::Absent`] for a name the hub does not hold.
    pub async fn remove(&self, name: &str) -> Result<Removal, MimicError> {
        let path = format!("{INSTANCES}/{}", encode_uri_component(name));
        let (status, text) = self.call("DELETE", &path, None).await?;
        match status {
            204 => Ok(Removal::Removed),
            // The hub's own 404 says which name it lacks; a 404 with no such body is a Mimic without the route.
            404 if serde_json::from_str::<Refusal>(&text).is_ok() => Ok(Removal::Absent),
            _ => Err(self.refusal(status, &text)),
        }
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), MimicError> {
        let url = format!("{}{path}", self.config.url);
        let authorization = format!("Bearer {}", self.config.key);
        let headers = [
            ("authorization", authorization.as_str()),
            ("accept", "application/json"),
            ("content-type", "application/json"),
        ];
        let reply = self
            .http
            .send(method, &url, &headers, body, Some(INSTANCE_TIMEOUT))
            .await
            .map_err(|e| MimicError::Unreachable {
                url: self.config.url.clone(),
                why: e.to_string(),
            })?;
        Ok((reply.status, reply.body))
    }

    fn refusal(&self, status: u16, text: &str) -> MimicError {
        let url = self.config.url.clone();
        match status {
            401 | 403 => MimicError::NotAdmin { url },
            404 | 405 => MimicError::NoInstanceAdmin { url },
            _ => MimicError::Status {
                url,
                status,
                text: match serde_json::from_str::<Refusal>(text) {
                    Ok(refusal) => format!("{status}: {}", refusal.error),
                    Err(_) => http_error(status, text),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests;
