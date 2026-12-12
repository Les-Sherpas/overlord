//! The signature of every webhook (Vigie → overlordd) and event (overlordd → Vigie): `v1=<hex HMAC-SHA256(key,
//! "<timestamp>.<id>." + raw body)>`, the key the 32 bytes its 64 hex digits spell, the timestamp unix seconds as an
//! integer. A request is taken when the signature matches (compared in constant time) and its timestamp is within
//! [`SKEW`] seconds of now. `tests/fixtures/hooks-vectors.json` pins the bytes both repositories agree on.

use aws_lc_rs::hmac;
use overlord_core::Error;

use crate::digest::hex;

/// The headers of a signed request.
pub const EVENT_ID_HEADER: &str = "Vigie-Event-Id";
pub const TIMESTAMP_HEADER: &str = "Vigie-Timestamp";
pub const SIGNATURE_HEADER: &str = "Vigie-Signature";

/// How far a timestamp may be from now, either way, in seconds.
pub const SKEW: f64 = 300.0;

const VERSION: &str = "v1=";

/// Why a request is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The signature is malformed or does not match the id, the timestamp and the body.
    BadSignature,
    /// The signature matches, the timestamp is more than [`SKEW`] seconds from now.
    Stale,
}

/// The shared HMAC key.
pub struct WebhookKey(hmac::Key);

impl std::fmt::Debug for WebhookKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebhookKey(…)")
    }
}

/// The bytes `digits` spell, none when it is not an even count of hex digits.
fn unhex(digits: &str) -> Option<Vec<u8>> {
    if !digits.len().is_multiple_of(2) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    digits
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(text, 16).ok()
        })
        .collect()
}

fn message(timestamp: i64, id: &str, body: &[u8]) -> Vec<u8> {
    let mut message = format!("{timestamp}.{id}.").into_bytes();
    message.extend_from_slice(body);
    message
}

impl WebhookKey {
    /// The key 64 hex digits spell (`vigie init` prints it that way).
    pub fn parse(digits: &str) -> Result<WebhookKey, Error> {
        let digits = digits.trim();
        let bytes = unhex(digits).filter(|bytes| bytes.len() == 32).ok_or_else(|| {
            Error::refused("that is not a webhook key: it is 64 hexadecimal digits, as `vigie init` printed it")
        })?;
        Ok(WebhookKey(hmac::Key::new(hmac::HMAC_SHA256, &bytes)))
    }

    /// `v1=<hex>` over `"<timestamp>.<id>." + body`.
    pub fn sign(&self, timestamp: i64, id: &str, body: &[u8]) -> String {
        let tag = hmac::sign(&self.0, &message(timestamp, id, body));
        format!("{VERSION}{}", hex(tag.as_ref()))
    }

    /// Whether `signature` is the signature of the request, then whether `timestamp` is within [`SKEW`] of `now`.
    pub fn verify(
        &self,
        now: f64,
        timestamp: i64,
        id: &str,
        body: &[u8],
        signature: &str,
    ) -> Result<(), Refusal> {
        let tag = signature
            .strip_prefix(VERSION)
            .and_then(unhex)
            .ok_or(Refusal::BadSignature)?;
        hmac::verify(&self.0, &message(timestamp, id, body), &tag)
            .map_err(|_| Refusal::BadSignature)?;
        #[allow(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "a unix timestamp is far below 2^53"
        )]
        let age = now - timestamp as f64;
        if age.abs() > SKEW {
            return Err(Refusal::Stale);
        }
        Ok(())
    }
}
