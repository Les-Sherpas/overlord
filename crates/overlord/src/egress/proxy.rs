//! The egress call itself ([`fetch`]): the checks, the owner's rate, the secret's consent and injection, the request,
//! and what is counted and logged of it (the owner, the method, the host, the status and the bytes; never a path, a
//! query, a header, a body or a value).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use overlord_core::http::{HttpClient, HttpFailure};
use overlord_core::{Env, Error};

use super::request::{Checked, EgressFetchAnswer, EgressFetchBody, Placement, blocked_ip, checked};
use super::store::{self, Consent};
use super::{Owner, secret};
use crate::api::ApiDeps;
use crate::api::http::ApiError;
use crate::locks::lock;

/// An owner's calls per minute.
pub const CALLS_PER_MINUTE: usize = 60;
const WINDOW_SECONDS: f64 = 60.0;
/// The largest answer body passed back.
pub const ANSWER_MAX_BYTES: usize = 2 * 1024 * 1024;
/// How long one call may take.
const TIMEOUT: Duration = Duration::from_secs(30);
/// What a secret's value reads as in an answer that echoes it.
const MASK: &str = "[secret]";

/// What overlordd holds of egress between calls: each owner's calls of the last minute, and the client.
#[derive(Debug, Default)]
pub struct Egress {
    calls: Mutex<HashMap<String, VecDeque<f64>>>,
    client: Mutex<Option<reqwest::Client>>,
}

/// The resolver of the egress client: a name that resolves to this machine or its private network is refused, so a
/// public name pointed at one reaches nothing [`super::request::host_problem`] refuses by address.
#[derive(Debug)]
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
                .await?
                .collect();
            if let Some(bad) = found.iter().find_map(|a| blocked_ip(a.ip()).err()) {
                return Err(format!("{host} resolves to {bad}").into());
            }
            let addrs: reqwest::dns::Addrs = Box::new(found.into_iter());
            Ok(addrs)
        })
    }
}

impl Egress {
    /// Count one call of `owner` (workspace and owner key) at `now`; past [`CALLS_PER_MINUTE`] in the last minute,
    /// count nothing and give the seconds until one leaves the window.
    pub fn take(&self, owner: &str, now: f64) -> Result<(), f64> {
        let mut held = lock(&self.calls);
        held.retain(|_, calls| calls.back().is_some_and(|at| now - at < WINDOW_SECONDS));
        let calls = held.entry(owner.to_owned()).or_default();
        while calls.front().is_some_and(|at| now - at >= WINDOW_SECONDS) {
            calls.pop_front();
        }
        if calls.len() >= CALLS_PER_MINUTE {
            let oldest = calls.front().copied().unwrap_or(now);
            return Err(WINDOW_SECONDS - (now - oldest));
        }
        calls.push_back(now);
        Ok(())
    }

    /// The egress client under `env`'s routes (a test's in-process host): no redirect is followed (a 3xx goes back to
    /// the caller, so a secret never follows it to another host), no proxy, names resolved by [`PublicOnly`].
    fn client(&self, env: &Env) -> Result<HttpClient, Error> {
        let mut held = lock(&self.client);
        if let Some(client) = held.as_ref() {
            return Ok(HttpClient::of_client(client.clone(), env));
        }
        let built = reqwest::Client::builder()
            .user_agent("overlord/1")
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(PublicOnly))
            .connect_timeout(Duration::from_secs(10))
            .timeout(TIMEOUT)
            .build()
            .map_err(Error::internal)?;
        *held = Some(built.clone());
        Ok(HttpClient::of_client(built, env))
    }
}

/// `owner` of workspace `key` calls out with `body`: checked, held to the owner's revocations and rate, its secret
/// injected once the user consented, sent, counted. The answer's body comes back as text with the secret masked.
pub async fn fetch(
    deps: &ApiDeps,
    key: &str,
    owner: &Owner,
    body: EgressFetchBody,
) -> Result<EgressFetchAnswer, ApiError> {
    let mut call =
        checked(body).map_err(|e| ApiError::http(StatusCode::BAD_REQUEST, e.message()))?;
    let now = deps.now();
    if store::host_revoked(&deps.db(), key, owner, &call.host)? {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            format!(
                "the user revoked {} for {} {}: it allows it again from its Network list",
                call.host,
                owner.kind(),
                owner.id()
            ),
        ));
    }
    if let Err(wait) = deps.egress.take(&format!("{key}\n{}", owner.key()), now) {
        return Err(ApiError::http(
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "{} {} made {CALLS_PER_MINUTE} calls in the last minute: try again in {}s",
                owner.kind(),
                owner.id(),
                wait.ceil()
            ),
        ));
    }
    let value = match call.secret.take() {
        None => None,
        Some(secret) => {
            let reference = secret.reference.shown();
            let consent = store::consent(
                &deps.db(),
                key,
                owner,
                &reference,
                &call.host,
                &secret.placement.shown(),
                now,
            )?;
            match consent {
                Consent::Granted => {}
                Consent::Pending(id) => {
                    return Err(ApiError::http(
                        StatusCode::FORBIDDEN,
                        format!(
                            "{} {} sends {reference} to {} only once the user allows it: approval #{id} waits for them in the panel; nothing was sent",
                            owner.kind(),
                            owner.id(),
                            call.host
                        ),
                    ));
                }
                Consent::Denied => {
                    return Err(ApiError::http(
                        StatusCode::FORBIDDEN,
                        format!(
                            "the user denied {} {} sending {reference} to {}; nothing was sent",
                            owner.kind(),
                            owner.id(),
                            call.host
                        ),
                    ));
                }
            }
            let value = secret::resolve(deps, key, owner, &secret.reference, &call.host).await?;
            let value = String::from_utf8(value).map_err(|_| {
                ApiError::http(
                    StatusCode::CONFLICT,
                    format!("{reference} is no text: it cannot go in a request"),
                )
            })?;
            inject(&mut call, &secret.placement, &secret.prefix, &value)?;
            Some(value)
        }
    };
    let client = deps.egress.client(&deps.env)?;
    let headers: Vec<(&str, &str)> = call
        .headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    let sent = client
        .bytes_within(
            call.method,
            call.url.as_str(),
            &headers,
            call.body.take(),
            Some(TIMEOUT),
            ANSWER_MAX_BYTES,
        )
        .await;
    let (status, bytes) = match &sent {
        Ok(reply) => (Some(reply.status), reply.body.len()),
        Err(_) => (None, 0),
    };
    store::record_call(
        &deps.db(),
        key,
        owner,
        &call.host,
        status,
        u64::try_from(bytes).unwrap_or(u64::MAX),
        deps.now(),
    )?;
    tracing::info!(
        "egress: {key} {} {} {} -> {} ({bytes} bytes)",
        owner.key(),
        call.method,
        call.host,
        status.map_or_else(|| "no answer".to_owned(), |s| s.to_string())
    );
    let reply = sent.map_err(|e| {
        let why = match e {
            HttpFailure::Transport(text) | HttpFailure::Refused(text) => text,
            HttpFailure::Status(error) => error.to_string(),
        };
        let why = value.as_deref().map_or(why.clone(), |v| mask(&why, v));
        ApiError::http(
            StatusCode::BAD_GATEWAY,
            format!("{} did not answer: {why}", call.host),
        )
    })?;
    let masked = |text: &str| {
        value
            .as_deref()
            .map_or_else(|| text.to_owned(), |v| mask(text, v))
    };
    let mut headers = BTreeMap::new();
    for (name, text) in &reply.headers {
        if name != "set-cookie" {
            headers
                .entry(name.clone())
                .and_modify(|all: &mut String| {
                    all.push_str(", ");
                    all.push_str(&masked(text));
                })
                .or_insert_with(|| masked(text));
        }
    }
    Ok(EgressFetchAnswer {
        status: reply.status,
        headers,
        body: masked(&String::from_utf8_lossy(&reply.body)),
    })
}

/// Put `prefix` and `value` where `placement` says.
fn inject(
    call: &mut Checked,
    placement: &Placement,
    prefix: &str,
    value: &str,
) -> Result<(), ApiError> {
    let full = format!("{prefix}{value}");
    match placement {
        Placement::Header(name) => {
            if reqwest::header::HeaderValue::from_str(&full).is_err() {
                return Err(ApiError::http(
                    StatusCode::CONFLICT,
                    "the secret's value holds a line break or a control character: it cannot go in a header",
                ));
            }
            call.headers.push((name.clone(), full));
        }
        Placement::Query(name) => {
            call.url.query_pairs_mut().append_pair(name, &full);
        }
    }
    Ok(())
}

/// `text` with every copy of `value`, as is or percent-encoded, read as [`MASK`].
fn mask(text: &str, value: &str) -> String {
    if value.is_empty() {
        return text.to_owned();
    }
    let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    let once = text.replace(value, MASK);
    if encoded == value {
        once
    } else {
        once.replace(&encoded, MASK)
    }
}

#[cfg(test)]
mod tests {
    use super::{CALLS_PER_MINUTE, Egress, mask};

    #[test]
    fn an_owner_makes_sixty_calls_a_minute_and_others_are_not_held_by_it() {
        let egress = Egress::default();
        for i in 0..CALLS_PER_MINUTE {
            assert!(
                egress
                    .take("a", f64::from(u32::try_from(i).unwrap_or(0)) * 0.5)
                    .is_ok()
            );
        }
        assert!(egress.take("a", 40.0).is_err());
        assert!(egress.take("b", 40.0).is_ok());
        assert!(egress.take("a", 61.0).is_ok(), "the oldest left the window");
    }

    #[test]
    fn a_value_is_masked_as_is_and_percent_encoded() {
        assert_eq!(mask("k=a b&k2=a+b&x", "a b"), "k=[secret]&k2=[secret]&x");
        assert_eq!(mask("nothing", ""), "nothing");
    }
}
