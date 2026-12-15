#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};

use super::{RELEASE_PUBLIC_KEY, ReleaseKey, SIGNATURE, SIGNED_PREFIX, SignatureError};

const SUMS: &[u8] = include_bytes!("../testdata/test-key/SHA256SUMS");
const SIG: &str = include_str!("../testdata/test-key/SHA256SUMS.sig");
const PUB: &str = include_str!("../testdata/test-key/key.pub");
/// A real release's SHA256SUMS and its signature by the release key.
const RELEASE_SUMS: &[u8] = include_bytes!("../testdata/v10.21.0/SHA256SUMS");
const RELEASE_SIG: &str = include_str!("../testdata/v10.21.0/SHA256SUMS.sig");

/// The throwaway signing key of the tests (seed bytes 1..=32), the one `scripts/release-sign.test.ts` signs the
/// `testdata/test-key` fixture with.
fn test_signer() -> Ed25519KeyPair {
    let seed: Vec<u8> = (1..=32).collect();
    Ed25519KeyPair::from_seed_unchecked(&seed).unwrap()
}

fn key_of(signer: &Ed25519KeyPair) -> ReleaseKey {
    ReleaseKey(signer.public_key().as_ref().try_into().unwrap())
}

/// The [`SIGNATURE`] text `signer` gives `sums`, as `scripts/release-sign.ts` writes it.
fn sign(signer: &Ed25519KeyPair, sums: &[u8]) -> String {
    use base64::Engine as _;
    let mut message = SIGNED_PREFIX.to_vec();
    message.extend_from_slice(sums);
    format!(
        "{}\n",
        base64::engine::general_purpose::STANDARD.encode(signer.sign(&message).as_ref())
    )
}

#[test]
fn a_signature_the_release_script_wrote_verifies_against_its_key() {
    let key = ReleaseKey::from_base64url(PUB).unwrap();
    key.verify(SUMS, SIG).unwrap();
    assert_eq!(key, key_of(&test_signer()), "the fixture is the test key's");
    assert_eq!(
        sign(&test_signer(), SUMS),
        SIG,
        "Ed25519 is deterministic: the Rust and script formats are the same bytes"
    );
}

#[test]
fn a_published_release_verifies_against_the_pinned_key() {
    ReleaseKey::pinned()
        .verify(RELEASE_SUMS, RELEASE_SIG)
        .unwrap();
    assert_eq!(ReleaseKey::pinned().to_base64url(), RELEASE_PUBLIC_KEY);
}

#[test]
fn a_forged_sha256sums_under_a_real_signature_is_refused_by_the_pinned_key() {
    let forged = String::from_utf8(RELEASE_SUMS.to_vec())
        .unwrap()
        .replacen("8c7b", "0000", 1);
    assert_ne!(forged.as_bytes(), RELEASE_SUMS);
    let err = ReleaseKey::pinned()
        .verify(forged.as_bytes(), RELEASE_SIG)
        .unwrap_err();
    assert!(
        matches!(&err, SignatureError::Refused(m) if m.contains("does not verify")),
        "{err:?}"
    );
}

#[test]
fn a_tampered_sha256sums_is_refused() {
    let key = ReleaseKey::from_base64url(PUB).unwrap();
    let mut tampered = SUMS.to_vec();
    tampered[0] = b'c';
    let err = key.verify(&tampered, SIG).unwrap_err();
    assert!(err.message().contains("does not verify"), "{err}");
    let mut longer = SUMS.to_vec();
    longer.extend_from_slice(b"cccc  evil.tar.gz\n");
    assert!(key.verify(&longer, SIG).is_err());
}

#[test]
fn a_signature_by_another_key_is_refused_by_the_pinned_key() {
    let pinned = ReleaseKey::pinned();
    assert_ne!(pinned, key_of(&test_signer()));
    let err = pinned.verify(SUMS, SIG).unwrap_err();
    assert!(err.message().contains(RELEASE_PUBLIC_KEY), "{err}");
    assert!(
        pinned
            .verify(RELEASE_SUMS, &sign(&test_signer(), RELEASE_SUMS))
            .is_err()
    );
}

#[test]
fn a_signature_without_the_domain_prefix_or_malformed_is_refused() {
    use base64::Engine as _;
    let signer = test_signer();
    let bare = base64::engine::general_purpose::STANDARD.encode(signer.sign(SUMS).as_ref());
    let key = key_of(&signer);
    assert!(key.verify(SUMS, &bare).is_err());
    assert!(key.verify(SUMS, "not base64!").is_err());
    assert!(key.verify(SUMS, "").is_err());
}

#[test]
fn an_absent_signature_file_is_refused_as_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let sums = dir.path().join("SHA256SUMS");
    std::fs::write(&sums, SUMS).unwrap();
    let key = key_of(&test_signer());
    let err = key
        .verify_files(&sums, &dir.path().join(SIGNATURE))
        .unwrap_err();
    assert!(
        matches!(&err, SignatureError::Refused(m) if m.contains("unsigned")),
        "{err:?}"
    );
    std::fs::write(dir.path().join(SIGNATURE), SIG).unwrap();
    key.verify_files(&sums, &dir.path().join(SIGNATURE))
        .unwrap();
}

#[test]
fn an_unreadable_sha256sums_is_no_verdict() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SIGNATURE), SIG).unwrap();
    let err = key_of(&test_signer())
        .verify_files(&dir.path().join("SHA256SUMS"), &dir.path().join(SIGNATURE))
        .unwrap_err();
    assert!(matches!(err, SignatureError::Unreadable(_)), "{err:?}");
}

#[test]
fn a_key_that_is_not_32_bytes_is_refused() {
    assert!(ReleaseKey::from_base64url("abc").is_err());
    assert!(ReleaseKey::from_base64url(&"A".repeat(44)).is_err());
}
