#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::{RELEASE_PUBLIC_KEY, ReleaseKey, SIGNATURE, key_of, sign, test_signer};

const SUMS: &[u8] = include_bytes!("../testdata/release-signature/SHA256SUMS");
const SIG: &str = include_str!("../testdata/release-signature/SHA256SUMS.sig");
const PUB: &str = include_str!("../testdata/release-signature/key.pub");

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
fn a_tampered_sha256sums_is_refused() {
    let key = ReleaseKey::from_base64url(PUB).unwrap();
    let mut tampered = SUMS.to_vec();
    tampered[0] = b'c';
    let err = key.verify(&tampered, SIG).unwrap_err();
    assert!(
        err.message().contains("does not verify"),
        "{}",
        err.message()
    );
    let mut longer = SUMS.to_vec();
    longer.extend_from_slice(b"cccc  evil.tar.gz\n");
    assert!(key.verify(&longer, SIG).is_err());
}

#[test]
fn a_signature_by_another_key_is_refused_by_the_pinned_key() {
    let pinned = ReleaseKey::pinned();
    assert_eq!(
        pinned,
        ReleaseKey::from_base64url(RELEASE_PUBLIC_KEY).unwrap()
    );
    assert_ne!(pinned, key_of(&test_signer()));
    assert!(pinned.verify(SUMS, SIG).is_err());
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
    assert!(err.message().contains("unsigned"), "{}", err.message());
    std::fs::write(dir.path().join(SIGNATURE), SIG).unwrap();
    key.verify_files(&sums, &dir.path().join(SIGNATURE))
        .unwrap();
}

#[test]
fn a_key_that_is_not_32_bytes_is_refused() {
    assert!(ReleaseKey::from_base64url("abc").is_err());
    assert!(ReleaseKey::from_base64url(&"A".repeat(44)).is_err());
}
