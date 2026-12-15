//! The release signature: who may publish a release a node installs. The release workflow signs the release's final
//! `SHA256SUMS` with the release's Ed25519 key (`scripts/release-sign.ts`) and publishes the signature beside it as
//! [`SIGNATURE`]; this binary pins the public half ([`RELEASE_PUBLIC_KEY`]) and trusts a line of `SHA256SUMS` only once
//! the signature over the whole file verifies against it ([`ReleaseKey::verify`]).
//!
//! Format: the signature covers [`SIGNED_PREFIX`] followed by the exact bytes of `SHA256SUMS`, nothing normalised. The
//! signature file holds the 64-byte Ed25519 signature in standard base64 (padded); surrounding whitespace is ignored.
//! The public key is the raw 32-byte Ed25519 key, base64url without padding.

use std::path::Path;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use overlord_core::Error;

/// The release asset holding the signature of `SHA256SUMS`.
pub const SIGNATURE: &str = "SHA256SUMS.sig";
/// The domain-separation prefix of the signed message; `scripts/release-sign.ts` signs the same.
pub const SIGNED_PREFIX: &[u8] = b"overlord release SHA256SUMS v1\n";
/// The public key of the release signing key (the `RELEASE_SIGNING_KEY` secret of the `release` environment), raw
/// 32-byte Ed25519, base64url without padding.
pub const RELEASE_PUBLIC_KEY: &str = "naK2m7xropqMIJB4eNynsBUWJgQ1OBiMeXxtwbFZrgI";

/// An Ed25519 public key that release signatures are checked against.
#[derive(Clone, PartialEq, Eq)]
pub struct ReleaseKey([u8; 32]);

impl std::fmt::Debug for ReleaseKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ReleaseKey")
            .field(&URL_SAFE_NO_PAD.encode(self.0))
            .finish()
    }
}

impl ReleaseKey {
    /// The key this binary pins: [`RELEASE_PUBLIC_KEY`].
    pub fn pinned() -> ReleaseKey {
        let raw = URL_SAFE_NO_PAD
            .decode(RELEASE_PUBLIC_KEY)
            .ok()
            .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
            .unwrap_or([0; 32]);
        ReleaseKey(raw)
    }

    /// The key whose raw 32 bytes `text` holds in base64url without padding; refused otherwise.
    pub fn from_base64url(text: &str) -> Result<ReleaseKey, Error> {
        URL_SAFE_NO_PAD
            .decode(text.trim())
            .ok()
            .and_then(|raw| <[u8; 32]>::try_from(raw).ok())
            .map(ReleaseKey)
            .ok_or_else(|| {
                Error::refused(format!(
                    "{text:?} is not a raw Ed25519 public key in base64url"
                ))
            })
    }

    /// `signature` (the text of [`SIGNATURE`]) is this key's signature over [`SIGNED_PREFIX`] and `sums`; refused
    /// otherwise, the refusal naming the rule.
    pub fn verify(&self, sums: &[u8], signature: &str) -> Result<(), Error> {
        let signature = STANDARD
            .decode(signature.trim())
            .ok()
            .filter(|s| s.len() == 64)
            .ok_or_else(|| {
                Error::refused(format!(
                    "{SIGNATURE} is not a base64 Ed25519 signature: the release is not installed"
                ))
            })?;
        let mut message = Vec::with_capacity(SIGNED_PREFIX.len() + sums.len());
        message.extend_from_slice(SIGNED_PREFIX);
        message.extend_from_slice(sums);
        UnparsedPublicKey::new(&ED25519, self.0)
            .verify(&message, &signature)
            .map_err(|_| {
                Error::refused(format!(
                    "{SIGNATURE} does not verify SHA256SUMS against the release key {}: the release is not installed",
                    URL_SAFE_NO_PAD.encode(self.0)
                ))
            })
    }

    /// The `SHA256SUMS` at `sums` is signed by this key in the [`SIGNATURE`] at `signature`; refused when the
    /// signature file is absent or does not verify.
    pub fn verify_files(&self, sums: &Path, signature: &Path) -> Result<(), Error> {
        let text = match std::fs::read_to_string(signature) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::refused(format!(
                    "the release carries no {SIGNATURE}: an unsigned release is not installed"
                )));
            }
            Err(e) => return Err(Error::internal(format!("{}: {e}", signature.display()))),
        };
        let bytes =
            std::fs::read(sums).map_err(|e| Error::internal(format!("{}: {e}", sums.display())))?;
        self.verify(&bytes, &text)
    }
}

/// The throwaway signing key of the tests (seed bytes 1..=32), the one `scripts/release-sign.test.ts` signs the
/// `testdata/release-signature` fixture with.
#[cfg(test)]
#[allow(clippy::expect_used, reason = "a fixed, valid test seed")]
pub(crate) fn test_signer() -> aws_lc_rs::signature::Ed25519KeyPair {
    let seed: Vec<u8> = (1..=32).collect();
    aws_lc_rs::signature::Ed25519KeyPair::from_seed_unchecked(&seed).expect("a 32-byte seed")
}

/// The public half of `signer`.
#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "an Ed25519 key pair's public half is 32 bytes"
)]
pub(crate) fn key_of(signer: &aws_lc_rs::signature::Ed25519KeyPair) -> ReleaseKey {
    use aws_lc_rs::signature::KeyPair as _;
    ReleaseKey::from_base64url(&URL_SAFE_NO_PAD.encode(signer.public_key().as_ref()))
        .expect("an Ed25519 public key")
}

/// The [`SIGNATURE`] text `signer` gives `sums`, as `scripts/release-sign.ts` writes it.
#[cfg(test)]
pub(crate) fn sign(signer: &aws_lc_rs::signature::Ed25519KeyPair, sums: &[u8]) -> String {
    let mut message = SIGNED_PREFIX.to_vec();
    message.extend_from_slice(sums);
    format!("{}\n", STANDARD.encode(signer.sign(&message).as_ref()))
}

#[cfg(test)]
mod tests;
