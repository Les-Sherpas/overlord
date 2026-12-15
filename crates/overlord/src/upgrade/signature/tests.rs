#![allow(clippy::unwrap_used, clippy::expect_used)]

use overlord_core::Error;

use super::{ReleaseKey, SIGNATURE, key_of, sign, test_signer};

const SUMS: &[u8] = b"aaaa  overlord-9.9.9-darwin-arm64.tar.gz\n";

#[test]
fn a_signature_the_tests_key_made_verifies_and_the_pinned_key_refuses_it() {
    let signature = sign(&test_signer(), SUMS);
    key_of(&test_signer()).verify(SUMS, &signature).unwrap();
    let err = ReleaseKey::pinned().verify(SUMS, &signature).unwrap_err();
    assert!(matches!(err, Error::Refused { .. }), "{err:?}");
    assert!(
        err.message().contains("does not verify"),
        "{}",
        err.message()
    );
}

#[test]
fn an_unsigned_release_is_refused_and_an_unreadable_one_is_internal() {
    let dir = tempfile::tempdir().unwrap();
    let sums = dir.path().join("SHA256SUMS");
    let key = key_of(&test_signer());
    std::fs::write(dir.path().join(SIGNATURE), sign(&test_signer(), SUMS)).unwrap();
    let err = key
        .verify_files(&sums, &dir.path().join(SIGNATURE))
        .unwrap_err();
    assert!(matches!(err, Error::Internal(_)), "{err:?}");
    std::fs::write(&sums, SUMS).unwrap();
    std::fs::remove_file(dir.path().join(SIGNATURE)).unwrap();
    let err = key
        .verify_files(&sums, &dir.path().join(SIGNATURE))
        .unwrap_err();
    assert!(matches!(err, Error::Refused { .. }), "{err:?}");
    assert!(err.message().contains("unsigned"), "{}", err.message());
}

#[test]
fn a_malformed_key_is_refused() {
    let err = ReleaseKey::from_base64url("abc").unwrap_err();
    assert!(matches!(err, Error::Refused { .. }), "{err:?}");
}
