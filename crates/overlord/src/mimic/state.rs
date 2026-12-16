//! How Mimic stands, as setup's preflight and `GET /api/mimic` say it: configured or not, answering, taking its key, and
//! what it serves.

use overlord_core::Env;
use serde::Serialize;

use super::{Gateway, MimicError, config};
use crate::usage::status::MimicRead;

/// Mimic as the setup sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Standing {
    /// `mimic.url` or the key is not set.
    Unconfigured,
    /// Nothing answers at `mimic.url`, it answers no model list, or the configuration cannot be read.
    Unreachable,
    /// It answers 401 or 403: the key is wrong.
    Refused,
    /// It takes the key but has no Claude account connected: its model routes answer 503 until one signs in.
    NoAccount,
    /// Its `/v1/models` answered with the key.
    Connected,
}

/// One look at Mimic: how it stands, its address when set, why when it is not connected, the ids it lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub standing: Standing,
    pub url: Option<String>,
    pub detail: Option<String>,
    pub models: Vec<String>,
}

/// Ask Mimic's `/v1/models` with the configured key.
pub async fn probe(env: &Env) -> Probe {
    let url = config::url(env).ok().flatten();
    let gateway = match Gateway::of(env) {
        Ok(gateway) => gateway,
        Err(e) => {
            // Only a setting that is not there is "not configured"; a broken one (a malformed `overlordd.json`, an
            // unreadable or invalid key file, no HTTP client) is a fault the card and the preflight must show.
            let standing = match e {
                MimicError::NotConfigured { .. } => Standing::Unconfigured,
                _ => Standing::Unreachable,
            };
            return Probe {
                standing,
                url,
                detail: Some(e.report()),
                models: Vec::new(),
            };
        }
    };
    match gateway.models().await {
        Ok(listed) => Probe {
            standing: Standing::Connected,
            url: Some(gateway.url().to_owned()),
            detail: None,
            models: listed.into_iter().map(|m| m.id).collect(),
        },
        Err(
            e @ MimicError::Status {
                status: 401 | 403, ..
            },
        ) => Probe {
            standing: Standing::Refused,
            url: Some(gateway.url().to_owned()),
            detail: Some(e.report()),
            models: Vec::new(),
        },
        Err(e) if e.is_no_account() => Probe {
            standing: Standing::NoAccount,
            url: Some(gateway.url().to_owned()),
            detail: Some(e.report()),
            models: Vec::new(),
        },
        Err(e) => Probe {
            standing: Standing::Unreachable,
            url: Some(gateway.url().to_owned()),
            detail: Some(e.report()),
            models: Vec::new(),
        },
    }
}

/// How Mimic stands, as the settings page's card draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MimicStatus {
    NotConfigured,
    Unreachable,
    /// It answers with its key but has no Claude account: the card offers the sign-in.
    NoAccount,
    Running,
}

/// What `GET /api/mimic` says.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MimicState {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub url: Option<String>,
    pub status: MimicStatus,
    /// Why it is not running.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub detail: Option<String>,
    /// The ids it lists, in its order.
    pub models: Vec<String>,
    /// Mimic's own flags, from its `/status`, when it answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub fallback_ready: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub restoring: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub pool_locked: Option<bool>,
    /// Epoch ms of this read.
    pub checked_at: f64,
}

/// [`probe`], plus Mimic's own flags from its `/status` (through `status`) while it answers.
pub async fn read(env: &Env, status: &dyn MimicRead, checked_at_ms: f64) -> MimicState {
    let probe = probe(env).await;
    let answered = if probe.standing == Standing::Connected {
        status.read().await
    } else {
        None
    };
    MimicState {
        status: match probe.standing {
            Standing::Unconfigured => MimicStatus::NotConfigured,
            Standing::Unreachable | Standing::Refused => MimicStatus::Unreachable,
            Standing::NoAccount => MimicStatus::NoAccount,
            Standing::Connected => MimicStatus::Running,
        },
        url: probe.url,
        detail: probe.detail,
        models: probe.models,
        fallback_ready: answered.as_ref().and_then(|s| s.fallback_ready),
        restoring: answered.as_ref().and_then(|s| s.restoring),
        pool_locked: answered.as_ref().and_then(|s| s.pool_locked),
        checked_at: checked_at_ms,
    }
}
