//! The release signature: who may publish a release a Mac or a node installs. The release workflow signs the release's
//! final `SHA256SUMS` with the release's Ed25519 key (`scripts/release-sign.ts`) and publishes the signature beside it
//! as [`SIGNATURE`]; overlord and Overlord.app pin the public half ([`RELEASE_PUBLIC_KEY`]) and trust a line of
//! `SHA256SUMS` only once the signature over the whole file verifies against it ([`ReleaseKey::verify`]).
//!
//! One crate, so the `overlord` binary (upgrades, nodes) and Overlord.app's executable (the first install, before any
//! release code runs: `Overlord verify-release`) pin the same key and read the same format. Its only dependencies are
//! aws-lc-rs and base64, so the app's executable stays small.
//!
//! Format: the signature covers [`SIGNED_PREFIX`] followed by the exact bytes of `SHA256SUMS`, nothing normalised. The
//! signature file holds the 64-byte Ed25519 signature in standard base64 (padded); surrounding whitespace is ignored.
//! The public key is the raw 32-byte Ed25519 key, base64url without padding.

use std::fmt;
use std::path::Path;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

/// The release asset holding the signature of `SHA256SUMS`.
pub const SIGNATURE: &str = "SHA256SUMS.sig";
/// The domain-separation prefix of the signed message; `scripts/release-sign.ts` signs the same.
pub const SIGNED_PREFIX: &[u8] = b"overlord release SHA256SUMS v1\n";
/// The public key of the release signing key (the `RELEASE_SIGNING_KEY` secret of the `release` environment), raw
/// 32-byte Ed25519, base64url without padding.
pub const RELEASE_PUBLIC_KEY: &str = "naK2m7xropqMIJB4eNynsBUWJgQ1OBiMeXxtwbFZrgI";

/// Why a release's signature is not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    /// The release is unsigned, mis-signed or forged, or a key is malformed: never installed.
    Refused(String),
    /// A file could not be read: the check did not run.
    Unreadable(String),
}

impl SignatureError {
    pub fn message(&self) -> &str {
        match self {
            SignatureError::Refused(message) | SignatureError::Unreadable(message) => message,
        }
    }
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SignatureError {}

/// An Ed25519 public key that release signatures are checked against.
#[derive(Clone, PartialEq, Eq)]
pub struct ReleaseKey([u8; 32]);

impl fmt::Debug for ReleaseKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ReleaseKey")
            .field(&URL_SAFE_NO_PAD.encode(self.0))
            .finish()
    }
}

impl ReleaseKey {
    /// The key overlord and Overlord.app pin: [`RELEASE_PUBLIC_KEY`].
    pub fn pinned() -> ReleaseKey {
        let raw = URL_SAFE_NO_PAD
            .decode(RELEASE_PUBLIC_KEY)
            .ok()
            .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
            .unwrap_or([0; 32]);
        ReleaseKey(raw)
    }

    /// The key whose raw 32 bytes `text` holds in base64url without padding; refused otherwise.
    pub fn from_base64url(text: &str) -> Result<ReleaseKey, SignatureError> {
        URL_SAFE_NO_PAD
            .decode(text.trim())
            .ok()
            .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
            .map(ReleaseKey)
            .ok_or_else(|| {
                SignatureError::Refused(format!(
                    "{text:?} is not a raw Ed25519 public key in base64url"
                ))
            })
    }

    /// The key in base64url without padding, as [`RELEASE_PUBLIC_KEY`] spells it.
    pub fn to_base64url(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    /// `signature` (the text of [`SIGNATURE`]) is this key's signature over [`SIGNED_PREFIX`] and `sums`; refused
    /// otherwise, the refusal naming the rule.
    pub fn verify(&self, sums: &[u8], signature: &str) -> Result<(), SignatureError> {
        let signature = STANDARD
            .decode(signature.trim())
            .ok()
            .filter(|s| s.len() == 64)
            .ok_or_else(|| {
                SignatureError::Refused(format!(
                    "{SIGNATURE} is not a base64 Ed25519 signature: the release is not installed"
                ))
            })?;
        let mut message = Vec::with_capacity(SIGNED_PREFIX.len() + sums.len());
        message.extend_from_slice(SIGNED_PREFIX);
        message.extend_from_slice(sums);
        UnparsedPublicKey::new(&ED25519, self.0)
            .verify(&message, &signature)
            .map_err(|_| {
                SignatureError::Refused(format!(
                    "{SIGNATURE} does not verify SHA256SUMS against the release key {}: the release is not installed",
                    self.to_base64url()
                ))
            })
    }

    /// The `SHA256SUMS` at `sums` is signed by this key in the [`SIGNATURE`] at `signature`; refused when the
    /// signature file is absent or does not verify.
    pub fn verify_files(&self, sums: &Path, signature: &Path) -> Result<(), SignatureError> {
        let text = match std::fs::read_to_string(signature) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SignatureError::Refused(format!(
                    "the release carries no {SIGNATURE}: an unsigned release is not installed"
                )));
            }
            Err(e) => {
                return Err(SignatureError::Unreadable(format!(
                    "{}: {e}",
                    signature.display()
                )));
            }
        };
        let bytes = std::fs::read(sums)
            .map_err(|e| SignatureError::Unreadable(format!("{}: {e}", sums.display())))?;
        self.verify(&bytes, &text)
    }
}

#[cfg(test)]
mod tests;
