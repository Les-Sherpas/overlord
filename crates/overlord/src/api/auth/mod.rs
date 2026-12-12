//! `src/api/auth/*`: the web app's passkey ceremonies and what they keep: sessions, challenges, passkeys, the
//! enrollment flag, the audit trail and the token buckets.

pub mod audit;
pub mod challenges;
pub mod enrolled;
pub mod limits;
pub mod passkey;
pub mod passkeys;
pub mod sessions;

/// Unpadded base64url (`Buffer#toString("base64url")`).
pub fn base64url(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Two byte strings equal, in time that depends on their length only.
pub fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
