//! Mimic's accounts, changed from overlordd: a sign-in started (`POST /oauth/start`, which answers Anthropic's
//! authorization URL) and finished with the code that page shows (`POST /oauth/finish {code, label?}`, which adds the
//! account), an account switched on or off or renamed (`PATCH /accounts/{id} {enabled?, label?}`), removed with its
//! credential (`DELETE /accounts/{id}`), the accounts put in a new order (`PUT /accounts/order {ids}`, every account
//! once: round-robin rotates in it). These are the pool's control routes (proxyd's `hub_routes`): on Mimic's control API at its root when
//! `control.json` is on this host, else on a hub's network router under `/control` with overlordd's instance key
//! ([`Reads`]). A Mimic at `mimic.url` that is no hub, or a hub older than these routes, answers them 404 or 405.

use std::fmt;
use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::{Reply, encode_uri_component};
use serde::Serialize;
use serde_json::{Value, json};

use super::error::MimicError;
use super::gateway::http_error;
use super::reads::Reads;

/// How long a start, a switch or a removal may take.
pub const CHANGE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a finish may take: Mimic exchanges the code with Anthropic before it answers.
pub const FINISH_TIMEOUT: Duration = Duration::from_secs(30);

/// Why an account change did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountsError {
    /// Mimic could not be asked: not set up, not answering, its key or token refused.
    Mimic(MimicError),
    /// Mimic at `url` serves no account routes (a 404 with no body, a 405): no hub, or a hub older than them.
    NoRoutes { url: String },
    /// Mimic refused the change with `status`, in its own words (`no such account`, `the pasted state does not match
    /// this sign-in`).
    Refused { status: u16, message: String },
}

impl fmt::Display for AccountsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountsError::Mimic(e) => write!(f, "{e}"),
            AccountsError::NoRoutes { url } => write!(
                f,
                "Mimic at {url} serves no account routes: it must be a Mimic hub (1.12.1 or later), or Mimic on this host"
            ),
            AccountsError::Refused { message, .. } => write!(f, "Mimic: {message}"),
        }
    }
}

impl std::error::Error for AccountsError {}

impl From<MimicError> for AccountsError {
    fn from(e: MimicError) -> AccountsError {
        AccountsError::Mimic(e)
    }
}

/// A change to one account, proxyd's `AccountChange`: each field present changes, each absent one stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AccountChange {
    /// Off: it stays listed with its credential, and Mimic routes nothing to it nor reads its usage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Its name; Mimic refuses an empty one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Mimic's account routes on the API [`Reads`] chooses.
#[derive(Debug, Clone)]
pub struct Accounts {
    api: Reads,
}

impl Accounts {
    /// The account routes of the Mimic `env` reaches: [`MimicError::NotConfigured`] while it reaches none.
    pub fn of(env: &Env) -> Result<Accounts, AccountsError> {
        Ok(Accounts {
            api: Reads::of(env)?,
        })
    }

    /// Starts a sign-in: the authorization URL to open. A new start replaces a sign-in Mimic still waits on.
    pub async fn start_sign_in(&self) -> Result<String, AccountsError> {
        let reply = self
            .call("POST", "/oauth/start", None, CHANGE_TIMEOUT)
            .await?;
        serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|v| v.get("url")?.as_str().map(str::to_owned))
            .filter(|url| !url.is_empty())
            .ok_or_else(|| {
                AccountsError::Mimic(MimicError::Unreachable {
                    url: self.api.url().to_owned(),
                    why: "its sign-in start answered no URL".to_owned(),
                })
            })
    }

    /// Finishes the sign-in Mimic waits on with `code`, the `<code>#<state>` its page shows; the account it adds is
    /// named `label` (Mimic's own default without one).
    pub async fn finish_sign_in(
        &self,
        code: &str,
        label: Option<&str>,
    ) -> Result<(), AccountsError> {
        let body = match label {
            Some(label) => json!({ "code": code, "label": label }),
            None => json!({ "code": code }),
        };
        self.call("POST", "/oauth/finish", Some(&body), FINISH_TIMEOUT)
            .await
            .map(drop)
    }

    /// Applies `change` to the account `id`.
    pub async fn change(&self, id: &str, change: &AccountChange) -> Result<(), AccountsError> {
        let body = json!(change);
        self.call("PATCH", &account_path(id), Some(&body), CHANGE_TIMEOUT)
            .await
            .map(drop)
    }

    /// Puts the accounts in the order of `ids`, which must name every account once (Mimic refuses another list).
    pub async fn reorder(&self, ids: &[String]) -> Result<(), AccountsError> {
        let body = json!({ "ids": ids });
        self.call("PUT", "/accounts/order", Some(&body), CHANGE_TIMEOUT)
            .await
            .map(drop)
    }

    /// Removes the account `id` and its credential from Mimic.
    pub async fn remove(&self, id: &str) -> Result<(), AccountsError> {
        self.call("DELETE", &account_path(id), None, CHANGE_TIMEOUT)
            .await
            .map(drop)
    }

    /// `method` on the pool's control route `route`, its 2xx reply; anything else as what it means.
    async fn call(
        &self,
        method: &str,
        route: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Reply, AccountsError> {
        let path = format!("{}{route}", self.api.control_prefix());
        let reply = self.api.send(method, &path, body, timeout).await?;
        match reply.status {
            200..=299 => Ok(reply),
            401 | 403 => Err(self.api.refused(reply.status).into()),
            404 if reply.body.trim().is_empty() => Err(AccountsError::NoRoutes {
                url: self.api.url().to_owned(),
            }),
            405 => Err(AccountsError::NoRoutes {
                url: self.api.url().to_owned(),
            }),
            status => Err(AccountsError::Refused {
                status,
                message: refusal(status, &reply.body),
            }),
        }
    }
}

fn account_path(id: &str) -> String {
    format!("/accounts/{}", encode_uri_component(id))
}

/// proxyd's refusal, `{"error": "<message>"}`: the message; a body of another shape as [`http_error`] reads it.
fn refusal(status: u16, body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("error")?.as_str().map(str::to_owned))
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| http_error(status, body))
}
