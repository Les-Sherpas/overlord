//! The release signature as overlord's upgrades and nodes check it: [`overlord_release_signature`] (the pinned key and
//! the format, shared with Overlord.app's first install) with its refusals as overlord [`Error`]s.

use std::path::Path;

use overlord_core::Error;
pub use overlord_release_signature::SIGNATURE;
use overlord_release_signature::SignatureError;

/// An Ed25519 public key that release signatures are checked against.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReleaseKey(overlord_release_signature::ReleaseKey);

fn to_error(err: SignatureError) -> Error {
    match err {
        SignatureError::Refused(message) => Error::refused(message),
        SignatureError::Unreadable(message) => Error::internal(message),
    }
}

impl ReleaseKey {
    /// The key this binary pins: [`overlord_release_signature::RELEASE_PUBLIC_KEY`].
    pub fn pinned() -> ReleaseKey {
        ReleaseKey(overlord_release_signature::ReleaseKey::pinned())
    }

    /// The key whose raw 32 bytes `text` holds in base64url without padding; refused otherwise.
    pub fn from_base64url(text: &str) -> Result<ReleaseKey, Error> {
        overlord_release_signature::ReleaseKey::from_base64url(text)
            .map(ReleaseKey)
            .map_err(to_error)
    }

    /// `signature` (the text of [`SIGNATURE`]) is this key's signature over the signed prefix and `sums`; refused
    /// otherwise, the refusal naming the rule.
    pub fn verify(&self, sums: &[u8], signature: &str) -> Result<(), Error> {
        self.0.verify(sums, signature).map_err(to_error)
    }

    /// The `SHA256SUMS` at `sums` is signed by this key in the [`SIGNATURE`] at `signature`; refused when the
    /// signature file is absent or does not verify.
    pub fn verify_files(&self, sums: &Path, signature: &Path) -> Result<(), Error> {
        self.0.verify_files(sums, signature).map_err(to_error)
    }
}

/// The throwaway signing key of the tests (seed bytes 1..=32), the one `scripts/release-sign.test.ts` signs
/// `crates/overlord-release-signature/testdata/test-key` with.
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
    use base64::Engine as _;
    ReleaseKey::from_base64url(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(signer.public_key().as_ref()),
    )
    .expect("an Ed25519 public key")
}

/// The [`SIGNATURE`] text `signer` gives `sums`, as `scripts/release-sign.ts` writes it.
#[cfg(test)]
pub(crate) fn sign(signer: &aws_lc_rs::signature::Ed25519KeyPair, sums: &[u8]) -> String {
    use base64::Engine as _;
    let mut message = overlord_release_signature::SIGNED_PREFIX.to_vec();
    message.extend_from_slice(sums);
    format!(
        "{}\n",
        base64::engine::general_purpose::STANDARD.encode(signer.sign(&message).as_ref())
    )
}

#[cfg(test)]
mod tests;
