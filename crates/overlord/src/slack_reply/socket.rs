//! Slack Socket Mode transport. An envelope is acknowledged only when its caller asks.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::header::{
    CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_EXTENSIONS, SEC_WEBSOCKET_KEY,
    SEC_WEBSOCKET_PROTOCOL, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::{client::generate_key, derive_accept_key},
    protocol::{Role, WebSocketConfig},
};
use url::Url;

const OPEN_URL: &str = "https://slack.com/api/apps.connections.open";
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(60);
const OPEN_RESPONSE_LIMIT: usize = 16 * 1024;
const FRAME_LIMIT: usize = 1024 * 1024;

#[derive(Debug)]
pub(super) enum SocketError {
    MissingAuth,
    InvalidAuth,
    UnsupportedConfiguration,
    Retryable(&'static str),
}

impl SocketError {
    pub(super) fn is_retryable(&self) -> bool {
        matches!(self, Self::Retryable(_))
    }
}

impl std::fmt::Display for SocketError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::MissingAuth => "Slack Socket Mode app token is missing",
            Self::InvalidAuth => "Slack Socket Mode app token was rejected",
            Self::UnsupportedConfiguration => "Slack Socket Mode configuration is unsupported",
            Self::Retryable(reason) => reason,
        })
    }
}

impl std::error::Error for SocketError {}

pub(super) enum Frame {
    Hello {
        app_id: String,
        connections: u32,
    },
    Disconnect,
    Envelope {
        id: String,
        // The inner Events API callback JSON; empty for an ACK-only envelope.
        payload: String,
    },
    Ignored,
}

pub(super) struct Socket {
    stream: WebSocketStream<reqwest::Upgraded>,
    silence_deadline: Instant,
}

impl Socket {
    pub(super) async fn connect(app_token: &str) -> Result<Self, SocketError> {
        if app_token.trim().is_empty() {
            return Err(SocketError::MissingAuth);
        }
        if !app_token
            .strip_prefix("xapp-")
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(token_byte))
        {
            return Err(SocketError::InvalidAuth);
        }
        // Use the existing reqwest rustls client for the HTTP/1 upgrade: its TLS provider
        // is selected locally, and Tungstenite only handles the upgraded stream's frames.
        let client = Client::builder()
            .http1_only()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(IO_TIMEOUT)
            .build()
            .map_err(|_| SocketError::UnsupportedConfiguration)?;
        let url = open(&client, app_token).await?;
        let stream = timeout(IO_TIMEOUT, upgrade(&client, url))
            .await
            .map_err(|_| SocketError::Retryable("Slack Socket Mode upgrade timed out"))??;
        let config = WebSocketConfig::default()
            .max_message_size(Some(FRAME_LIMIT))
            .max_frame_size(Some(FRAME_LIMIT));
        Ok(Self {
            stream: WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await,
            silence_deadline: Instant::now() + SILENCE_TIMEOUT,
        })
    }

    pub(super) async fn next(&mut self) -> Result<Frame, SocketError> {
        // Stream::next is cancellation-safe; store the deadline across cancelled calls.
        let frame = timeout_at(self.silence_deadline, self.stream.next())
            .await
            .map_err(|_| SocketError::Retryable("Slack Socket Mode socket stalled"))?
            .ok_or(SocketError::Retryable("Slack Socket Mode socket ended"))?
            .map_err(|_| SocketError::Retryable("Slack Socket Mode receive failed"))?;
        self.silence_deadline = Instant::now() + SILENCE_TIMEOUT;
        match frame {
            Message::Text(text) => decode(&text),
            Message::Close(_) => Ok(Frame::Disconnect),
            Message::Ping(_) => {
                // Tungstenite queues the corresponding Pong when it reads the Ping.
                timeout(IO_TIMEOUT, self.stream.flush())
                    .await
                    .map_err(|_| SocketError::Retryable("Slack Socket Mode heartbeat timed out"))?
                    .map_err(|_| SocketError::Retryable("Slack Socket Mode heartbeat failed"))?;
                Ok(Frame::Ignored)
            }
            Message::Pong(_) | Message::Binary(_) | Message::Frame(_) => Ok(Frame::Ignored),
        }
    }

    pub(super) async fn ack(&mut self, id: &str) -> Result<(), SocketError> {
        let message = encode_ack(id)?;
        timeout(IO_TIMEOUT, self.stream.send(Message::Text(message.into())))
            .await
            .map_err(|_| SocketError::Retryable("Slack Socket Mode ACK timed out"))?
            .map_err(|_| SocketError::Retryable("Slack Socket Mode ACK failed"))
    }
}

fn token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

#[derive(Deserialize)]
struct OpenResponse {
    ok: bool,
    url: Option<String>,
    error: Option<String>,
}

async fn open(client: &Client, app_token: &str) -> Result<Url, SocketError> {
    let mut response = client
        .post(OPEN_URL)
        .bearer_auth(app_token)
        .send()
        .await
        .map_err(|_| SocketError::Retryable("Slack Socket Mode URL request failed"))?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(SocketError::InvalidAuth),
        status
            if status.is_server_error()
                || matches!(
                    status,
                    StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
                ) =>
        {
            return Err(SocketError::Retryable(
                "Slack Socket Mode URL service unavailable",
            ));
        }
        _ => return Err(SocketError::UnsupportedConfiguration),
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| SocketError::Retryable("Slack Socket Mode URL response failed"))?
    {
        if chunk.len() > OPEN_RESPONSE_LIMIT - body.len() {
            return Err(SocketError::Retryable(
                "Slack Socket Mode URL response is invalid",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    let response: OpenResponse = serde_json::from_slice(&body)
        .map_err(|_| SocketError::Retryable("Slack Socket Mode URL response is invalid"))?;
    if !response.ok {
        return Err(open_failure(response.error.as_deref()));
    }
    slack_socket_url(
        response
            .url
            .as_deref()
            .ok_or(SocketError::Retryable("Slack Socket Mode URL is missing"))?,
    )
}

fn open_failure(code: Option<&str>) -> SocketError {
    match code {
        Some(
            "invalid_auth"
            | "not_authed"
            | "token_revoked"
            | "account_inactive"
            | "not_allowed_token_type"
            | "token_expired",
        ) => SocketError::InvalidAuth,
        Some(
            "missing_scope"
            | "not_allowed"
            | "socket_mode_disabled"
            | "not_allowed_for_app_type"
            | "feature_not_enabled",
        ) => SocketError::UnsupportedConfiguration,
        _ => SocketError::Retryable("Slack Socket Mode URL service rejected the request"),
    }
}

fn slack_socket_url(raw: &str) -> Result<Url, SocketError> {
    let mut url = Url::parse(raw).map_err(|_| SocketError::UnsupportedConfiguration)?;
    if url.scheme() != "wss"
        || !url
            .host_str()
            .is_some_and(|host| host.ends_with(".slack.com"))
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.path() != "/link/"
    {
        return Err(SocketError::UnsupportedConfiguration);
    }
    // reqwest upgrades the equivalent HTTPS URL; this is never given an Authorization header.
    url.set_scheme("https")
        .map_err(|()| SocketError::UnsupportedConfiguration)?;
    Ok(url)
}

async fn upgrade(client: &Client, url: Url) -> Result<reqwest::Upgraded, SocketError> {
    let key = generate_key();
    let accept = derive_accept_key(key.as_bytes());
    let response = client
        .get(url)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, key)
        .send()
        .await
        .map_err(|_| SocketError::Retryable("Slack Socket Mode upgrade request failed"))?;
    if response.status() != StatusCode::SWITCHING_PROTOCOLS
        || !has_header_token(&response, CONNECTION, "upgrade")
        || !has_header_token(&response, UPGRADE, "websocket")
        || response
            .headers()
            .get(SEC_WEBSOCKET_ACCEPT)
            .map(reqwest::header::HeaderValue::as_bytes)
            != Some(accept.as_bytes())
        || response.headers().contains_key(SEC_WEBSOCKET_EXTENSIONS)
        || response.headers().contains_key(SEC_WEBSOCKET_PROTOCOL)
    {
        return Err(SocketError::Retryable(
            "Slack Socket Mode upgrade was refused",
        ));
    }
    response
        .upgrade()
        .await
        .map_err(|_| SocketError::Retryable("Slack Socket Mode upgrade failed"))
}

fn has_header_token(response: &Response, name: reqwest::header::HeaderName, token: &str) -> bool {
    response.headers().get_all(name).iter().any(|value| {
        value.to_str().is_ok_and(|value| {
            value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(token))
        })
    })
}

#[derive(Deserialize)]
struct WireFrame<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(borrow)]
    envelope_id: Option<&'a RawValue>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
    #[serde(borrow)]
    connection_info: Option<&'a RawValue>,
    #[serde(borrow)]
    num_connections: Option<&'a RawValue>,
}

fn field<'a, T: Deserialize<'a>>(value: Option<&'a RawValue>) -> Option<T> {
    serde_json::from_str(value?.get()).ok()
}

fn callback(raw: &RawValue) -> bool {
    #[derive(Deserialize)]
    struct Payload<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        #[serde(borrow)]
        event: Option<&'a RawValue>,
    }
    serde_json::from_str::<Payload<'_>>(raw.get()).is_ok_and(|value| {
        value.kind == "app_rate_limited"
            || value.kind == "event_callback"
                && value
                    .event
                    .is_some_and(|event| event.get().starts_with('{'))
    })
}

pub(super) fn decode(text: &str) -> Result<Frame, SocketError> {
    let Ok(value) = serde_json::from_str::<WireFrame<'_>>(text) else {
        return Ok(Frame::Ignored);
    };
    let kind: Option<&str> = field(value.kind);
    if let Some(id) = field::<&str>(value.envelope_id).filter(|id| !id.is_empty()) {
        let payload = value
            .payload
            .filter(|raw| kind == Some("events_api") && callback(raw))
            .map_or_else(String::new, |raw| raw.get().to_owned());
        return Ok(Frame::Envelope {
            id: id.to_owned(),
            payload,
        });
    }
    match kind {
        Some("hello") => {
            #[derive(Deserialize)]
            struct Info<'a> {
                app_id: &'a str,
            }
            let app = field::<Info<'_>>(value.connection_info)
                .filter(|info| !info.app_id.is_empty())
                .ok_or(SocketError::UnsupportedConfiguration)?;
            let connections =
                field(value.num_connections).ok_or(SocketError::UnsupportedConfiguration)?;
            Ok(Frame::Hello {
                app_id: app.app_id.to_owned(),
                connections,
            })
        }
        Some("disconnect") => Ok(Frame::Disconnect),
        _ => Ok(Frame::Ignored),
    }
}

#[derive(Serialize)]
struct Acknowledgement<'a> {
    envelope_id: &'a str,
}

fn encode_ack(id: &str) -> Result<String, SocketError> {
    serde_json::to_string(&Acknowledgement { envelope_id: id })
        .map_err(|_| SocketError::Retryable("Slack Socket Mode ACK encoding failed"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic)]

    use super::*;

    #[test]
    fn socket_control_frames_discard_reconnect_urls_and_reasons() {
        let hello =
            r#"{"type":"hello","connection_info":{"app_id":"ASYNTHETIC"},"num_connections":2}"#;
        assert!(matches!(
            decode(hello),
            Ok(Frame::Hello { app_id, connections: 2 }) if app_id == "ASYNTHETIC"
        ));
        assert!(matches!(
            decode(r#"{"type":"hello","connection_info":{"app_id":"ASYNTHETIC"}}"#),
            Err(SocketError::UnsupportedConfiguration)
        ));
        let disconnect = r#"{"type":"disconnect","reason":"synthetic private reason","url":"wss://evil.invalid/link/"}"#;
        assert!(matches!(decode(disconnect), Ok(Frame::Disconnect)));
    }

    #[test]
    fn socket_delivers_both_copies_for_durable_processing_and_ack() {
        let text = r#"{"type":"events_api","envelope_id":"synthetic-1","payload":{"type":"event_callback","event":{"type":"message","text":"synthetic message"}},"accepts_response_payload":false}"#;
        for frame in [decode(text), decode(text)] {
            let Ok(Frame::Envelope { id, payload }) = frame else {
                panic!("expected a callback envelope");
            };
            assert_eq!(id, "synthetic-1");
            assert_eq!(
                payload,
                r#"{"type":"event_callback","event":{"type":"message","text":"synthetic message"}}"#
            );
        }
    }

    #[test]
    fn socket_acks_non_events_and_broken_callback_shapes_without_payloads() {
        for text in [
            r#"{"type":"interactive","envelope_id":"synthetic-2","payload":{"text":"private"}}"#,
            r#"{"type":"events_api","envelope_id":"synthetic-2","payload":"private"}"#,
            r#"{"type":"events_api","envelope_id":"synthetic-2","payload":{"type":"event_callback","event":null,"text":"private"}}"#,
            r#"{"type":19,"envelope_id":"synthetic-2","payload":"private"}"#,
        ] {
            let Ok(Frame::Envelope { id, payload }) = decode(text) else {
                panic!("expected an ACK-only envelope");
            };
            assert_eq!(payload, "");
            assert_eq!(
                encode_ack(&id).ok().as_deref(),
                Some(r#"{"envelope_id":"synthetic-2"}"#)
            );
        }
        assert!(matches!(
            decode(r#"{"envelope_id":19,"payload":"private"}"#),
            Ok(Frame::Ignored)
        ));
        assert!(matches!(
            decode(r#"{"envelope_id":"synthetic-2",{"#),
            Ok(Frame::Ignored)
        ));
        assert_eq!(
            encode_ack("synthetic\"id").ok().as_deref(),
            Some(r#"{"envelope_id":"synthetic\"id"}"#)
        );
    }

    #[test]
    fn socket_only_upgrades_trusted_slack_tls_link_urls_without_leaking_tickets() {
        assert!(
            slack_socket_url("wss://wss-primary.slack.com/link/?ticket=synthetic-ticket").is_ok()
        );
        for url in [
            "ws://wss-primary.slack.com/link/?ticket=synthetic-ticket",
            "wss://wss-primary.slack.com.evil.invalid/link/?ticket=synthetic-ticket",
            "wss://wss-primary.slack.com@evil.invalid/link/?ticket=synthetic-ticket",
            "wss://evil.invalid@wss-primary.slack.com/link/?ticket=synthetic-ticket",
            "wss://wss-primary.slack.com:8443/link/?ticket=synthetic-ticket",
            "wss://wss-primary.slack.com/other/?ticket=synthetic-ticket",
        ] {
            let Err(error) = slack_socket_url(url) else {
                panic!("accepted an untrusted upgrade URL");
            };
            assert!(!error.is_retryable());
            assert!(!format!("{error} {error:?}").contains("synthetic-ticket"));
        }
    }

    #[test]
    fn socket_errors_classify_auth_and_configuration_without_exposing_slack_errors() {
        assert!(matches!(
            open_failure(Some("invalid_auth")),
            SocketError::InvalidAuth
        ));
        assert!(matches!(
            open_failure(Some("missing_scope")),
            SocketError::UnsupportedConfiguration
        ));
        let error = open_failure(Some("synthetic private reason"));
        assert!(error.is_retryable());
        assert!(!format!("{error} {error:?}").contains("synthetic private reason"));
    }
}
