//! Where overlord sees an Anthropic 429, each read-only: the sessions' session tails (Overlord's own files), and Mimic
//! (`/status` and `/requests` on its control API with its control token, else on its gateway with the gateway key), read
//! here. A reader never calls Anthropic, never writes to what it reads, and never relays a token. Design:
//! `docs/specs/2026-11-25-anthropic-429-watch-design.md`.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use overlord_core::state::{iso_millis, parse_ts};
use overlord_core::{Env, Error};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::mimic::{MimicError, Reads};
use crate::session_files::entry::tail_error;

/// What a sighting is about: Anthropic's usage endpoint, or an inference request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Usage,
    Inference,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Usage => "usage",
            Kind::Inference => "inference",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        match text {
            "usage" => Some(Kind::Usage),
            "inference" => Some(Kind::Inference),
            _ => None,
        }
    }
}

/// A source only counts as one when it saw a 429: a cooldown or a failed poll states no reason, so neither is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Session,
    MimicStatus,
    MimicRequest,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Session => "session",
            Source::MimicStatus => "mimic-status",
            Source::MimicRequest => "mimic-request",
        }
    }
}

pub const SOURCES: [Source; 3] = [Source::Session, Source::MimicStatus, Source::MimicRequest];

#[derive(Debug, Clone, PartialEq)]
pub struct Sighting {
    pub kind: Kind,
    pub source: Source,
    /// `mimic:<key>`, mimic's own account key; none when the source names none.
    pub account: Option<String>,
    pub email: Option<String>,
    /// Epoch seconds.
    pub at: f64,
    /// One line for the ticket body: endpoint, status, request id, error text, session, as the source gives them.
    pub detail: String,
}

/// `Date.parse` of an ISO timestamp, in epoch seconds; none when it does not parse.
fn date_parse(text: &str) -> Option<f64> {
    parse_ts(text).ok().filter(|t| t.is_finite())
}

/// How long a session's last 429 counts as live, as the supervisor's incident window counts provider errors.
const SESSION_WINDOW: f64 = 600.0;

/// The account key of a refusal that booked no account: mimic's own, the same one [`mac_sightings`] gives it.
const MIMIC_UNATTRIBUTED: &str = "mimic:unattributed";

/// mimic answers this body from its pool guard, before it books an account: that 429 never reached Anthropic.
const MIMIC_POOL_REFUSAL: &str = "pool quota exhausted";

/// One live session and the session file it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEntry {
    pub name: String,
    pub session_file: Option<String>,
}

/// Live sessions whose session tail ends in an Anthropic 429. The session names the session, never the credential.
pub fn session_sightings(sessions: &[SessionEntry], now: f64) -> Vec<Sighting> {
    let mut out = Vec::new();
    for entry in sessions {
        let Some(session_file) = entry.session_file.as_deref().map(Path::new) else {
            continue;
        };
        if !session_file.exists() {
            continue;
        }
        let Some(err) = tail_error(session_file, now, SESSION_WINDOW) else {
            continue;
        };
        if err.status != Some(429) {
            continue;
        }
        let model = err.model.as_deref().unwrap_or("");
        // Anthropic's own, as every ref is Mimic's now: `mimic/…`, or an older `anthropic/…`, or a bare Claude id (the
        // agent's entry keeps the provider apart). An OpenRouter `~anthropic/claude…` 429 is OpenRouter's limit, not
        // Anthropic's.
        if !(model.starts_with("anthropic/")
            || model.starts_with("mimic/")
            || (!model.contains('/') && model.contains("claude")))
        {
            continue;
        }
        let retries = if err.retries > 1 {
            format!(" ({}×)", err.retries)
        } else {
            String::new()
        };
        out.push(Sighting {
            kind: Kind::Inference,
            source: Source::Session,
            account: err
                .message
                .contains(MIMIC_POOL_REFUSAL)
                .then(|| MIMIC_UNATTRIBUTED.to_owned()),
            email: None,
            at: err.since.unwrap_or(now),
            detail: format!("{}: {}{retries}", entry.name, err.message),
        });
    }
    out
}

/// The answer of one Mimic read, the fields the watch reads and no other:
/// `{"accounts": [{key, label, lastError: {status, at, retryAt, refusal: {requestId, organizationId, rateLimit,
/// errorType, errorMessage, body}}}], "requests": [{seq, at, route, status, accountId, upstreamRequestId, error}]}`.
pub trait MimicFeed: Send + Sync + std::fmt::Debug {
    fn read(&self) -> crate::usage::status::BoxFuture<'_, Result<String, FeedError>>;
}

/// Why a Mimic read gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    /// No Mimic to read: no `control.json` on this host and no `mimic.url` or key for its gateway. No source, no failure.
    NotConfigured,
    /// Mimic answered 404 on `/status` or `/requests` (a gateway before Mimic 1.7.0): it does not serve them. No source,
    /// no failure.
    NotServed(String),
    /// It was asked and failed: why.
    Failed(String),
}

/// How long each of the two reads may take.
const MAC_TIMEOUT: Duration = Duration::from_secs(10);

/// Mimic's `GET /status` (its accounts' last usage errors) and `GET /requests?limit=200`, on its control API when it is on
/// this host, else on its gateway ([`Reads`]). Only the fields the watch reads leave this type: `/status` also carries
/// more than a watch should relay.
#[derive(Debug, Clone)]
pub struct HttpFeed {
    pub env: Env,
}

impl MimicFeed for HttpFeed {
    fn read(&self) -> crate::usage::status::BoxFuture<'_, Result<String, FeedError>> {
        Box::pin(async move {
            let failed = |e: MimicError| {
                let why = format!("mimic read: {}", e.report());
                if e.status() == Some(404) {
                    FeedError::NotServed(why)
                } else {
                    FeedError::Failed(why)
                }
            };
            let reads = match Reads::of(&self.env) {
                Ok(reads) => reads,
                Err(MimicError::NotConfigured { .. }) => return Err(FeedError::NotConfigured),
                Err(e) => return Err(failed(e)),
            };
            let status = reads
                .get_json("/status", MAC_TIMEOUT)
                .await
                .map_err(failed)?;
            let requests = reads
                .get_json("/requests?limit=200", MAC_TIMEOUT)
                .await
                .map_err(failed)?;
            let pick = |from: &Value, keys: &[&str]| -> Value {
                Value::Object(
                    keys.iter()
                        .map(|k| {
                            (
                                (*k).to_owned(),
                                from.get(*k).cloned().unwrap_or(Value::Null),
                            )
                        })
                        .collect(),
                )
            };
            let list = |v: &Value, pointer: &str, keys: &[&str]| -> Vec<Value> {
                v.pointer(pointer)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|x| pick(x, keys))
                    .collect()
            };
            // mimic's refusal holds response headers and error texts only, never a request header; picking its
            // fields keeps a field a later mimic adds from leaving this type unread.
            let pick_object = |from: &Value, keys: &[&str]| -> Value {
                if from.is_object() {
                    pick(from, keys)
                } else {
                    Value::Null
                }
            };
            let accounts = list(&status, "/usage/accounts", &["key", "label", "lastError"])
                .into_iter()
                .map(|mut account| {
                    if let Some(last_error) = account.get_mut("lastError") {
                        let mut kept =
                            pick_object(last_error, &["status", "at", "retryAt", "refusal"]);
                        if let Some(refusal) = kept.get_mut("refusal") {
                            *refusal = pick_object(
                                refusal,
                                &[
                                    "requestId",
                                    "organizationId",
                                    "rateLimit",
                                    "errorType",
                                    "errorMessage",
                                    "body",
                                ],
                            );
                        }
                        *last_error = kept;
                    }
                    account
                })
                .collect::<Vec<_>>();
            Ok(json!({
                "accounts": accounts,
                "requests": list(
                    &requests,
                    "/requests",
                    &["seq", "at", "route", "status", "accountId", "upstreamRequestId", "error"],
                ),
            })
            .to_string())
        })
    }
}

#[derive(Debug, Deserialize)]
struct MacError {
    status: Option<f64>,
    at: f64,
    #[serde(rename = "retryAt")]
    retry_at: f64,
    #[serde(default)]
    refusal: Option<MacRefusal>,
}

/// What mimic kept of a refused usage poll's answer (its `UsageRefusal`): response headers and Anthropic's JSON error,
/// else the body's start, each already cut by mimic to 300 characters.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MacRefusal {
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    organization_id: Option<String>,
    /// Every `anthropic-ratelimit-*` response header, by its lowercased name.
    #[serde(default)]
    rate_limit: Option<BTreeMap<String, String>>,
    #[serde(default)]
    error_type: Option<String>,
    #[serde(default)]
    error_message: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

/// `text` on one line: a sighting's detail is one bullet of the ticket body.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A usage poll's 429 as one line: `mimic's usage poll got 429 rate_limit_error: <message>, request-id req_…,
/// anthropic-organization-id …, anthropic-ratelimit-… …, retry at …`; only what mimic kept is said.
fn usage_detail(err: &MacError) -> Result<String, Error> {
    let refusal = err.refusal.as_ref();
    let field = |pick: fn(&MacRefusal) -> &Option<String>| {
        refusal
            .and_then(|r| pick(r).as_deref())
            .map(one_line)
            .filter(|t| !t.is_empty())
    };
    let mut head = "mimic's usage poll got 429".to_owned();
    if let Some(kind) = field(|r| &r.error_type) {
        head.push(' ');
        head.push_str(&kind);
    }
    if let Some(said) = field(|r| &r.error_message).or_else(|| field(|r| &r.body)) {
        head.push_str(": ");
        head.push_str(&said);
    }
    let mut parts = vec![head];
    parts.extend(field(|r| &r.request_id).map(|id| format!("request-id {id}")));
    parts.extend(
        field(|r| &r.organization_id).map(|org| format!("anthropic-organization-id {org}")),
    );
    parts.extend(
        refusal
            .and_then(|r| r.rate_limit.as_ref())
            .into_iter()
            .flatten()
            .filter(|(name, _)| name.starts_with("anthropic-ratelimit-"))
            .map(|(name, value)| format!("{name} {}", one_line(value))),
    );
    parts.push(format!("retry at {}", iso_millis(err.retry_at / 1000.0)?));
    Ok(parts.join(", "))
}

#[derive(Debug, Deserialize)]
struct MacAccount {
    key: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default, rename = "lastError")]
    last_error: Option<MacError>,
}

#[derive(Debug, Deserialize)]
struct MacRequest {
    seq: f64,
    at: String,
    #[serde(default)]
    route: Option<String>,
    status: f64,
    #[serde(default, rename = "accountId")]
    account_id: Option<String>,
    #[serde(default, rename = "upstreamRequestId")]
    upstream_request_id: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MacOutput {
    accounts: Vec<MacAccount>,
    requests: Vec<MacRequest>,
}

/// mimic's cursors: the last request `seq` read, and per account the last `lastError.at` (ms) read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MacCursors {
    pub seq: f64,
    pub errors: BTreeMap<String, f64>,
}

/// One read of mimic.
#[derive(Debug, Clone, PartialEq)]
pub enum MacRead {
    Ok {
        sightings: Vec<Sighting>,
        cursors: MacCursors,
    },
    /// `missing`: Mimic's control API is not on this host, or does not serve `/status`/`/requests`, which is no failure.
    Failed { why: String, missing: bool },
}

/// Mimic's 429s, from one read: a usage poll whose `lastError` is a 429, and requests answered 429. Mimic's accounts are its
/// own engine keys, so they are keyed `mimic:<key>`. A `seq` below the cursor means Mimic restarted (its log starts over), so
/// the cursor starts over too. An overlord with no Mimic configured has no Mimic to read.
pub async fn mac_sightings(feed: &dyn MimicFeed, cursors: &MacCursors) -> Result<MacRead, Error> {
    let text = match feed.read().await {
        Ok(text) => text,
        Err(FeedError::NotConfigured) => {
            return Ok(MacRead::Failed {
                why: "mimic not configured".to_owned(),
                missing: true,
            });
        }
        Err(FeedError::NotServed(why)) => return Ok(MacRead::Failed { why, missing: true }),
        Err(FeedError::Failed(why)) => {
            return Ok(MacRead::Failed {
                why,
                missing: false,
            });
        }
    };
    let Ok(parsed) = serde_json::from_str::<MacOutput>(text.trim()) else {
        return Ok(MacRead::Failed {
            why: "mimic's answer was not the expected JSON".to_owned(),
            missing: false,
        });
    };
    let labels: BTreeMap<&str, Option<&str>> = parsed
        .accounts
        .iter()
        .map(|a| (a.key.as_str(), a.label.as_deref()))
        .collect();
    let mut sightings = Vec::new();
    let mut errors = cursors.errors.clone();
    for a in &parsed.accounts {
        let Some(err) = &a.last_error else {
            continue;
        };
        if err.status != Some(429.0) || err.at <= cursors.errors.get(&a.key).copied().unwrap_or(0.0)
        {
            continue;
        }
        errors.insert(a.key.clone(), err.at);
        sightings.push(Sighting {
            kind: Kind::Usage,
            source: Source::MimicStatus,
            account: Some(format!("mimic:{}", a.key)),
            email: a.label.clone(),
            at: err.at / 1000.0,
            detail: usage_detail(err)?,
        });
    }
    let top = parsed
        .requests
        .iter()
        .fold(0.0_f64, |max, r| max.max(r.seq));
    let since = if top < cursors.seq { 0.0 } else { cursors.seq };
    for r in &parsed.requests {
        #[allow(
            clippy::float_cmp,
            reason = "an HTTP status, a whole number compared as TS compares it"
        )]
        if r.seq <= since || r.status != 429.0 {
            continue;
        }
        let key = r
            .account_id
            .as_deref()
            .filter(|a| !a.is_empty())
            .map(|a| format!("acct-{a}"));
        let detail = [
            r.route.clone(),
            r.upstream_request_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .map(|id| format!("request-id {id}")),
            r.error.clone(),
        ]
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        sightings.push(Sighting {
            kind: Kind::Inference,
            source: Source::MimicRequest,
            account: Some(
                key.as_ref()
                    .map_or_else(|| MIMIC_UNATTRIBUTED.to_owned(), |k| format!("mimic:{k}")),
            ),
            email: key
                .as_deref()
                .and_then(|k| labels.get(k).copied().flatten())
                .map(str::to_owned),
            at: date_parse(&r.at).unwrap_or(0.0),
            detail,
        });
    }
    Ok(MacRead::Ok {
        sightings,
        cursors: MacCursors {
            seq: since.max(top),
            errors,
        },
    })
}
