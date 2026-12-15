//! The API's bearer token and the first passkey's enrollment password, each one [`ensure_secret`] file under the
//! state dir.

use std::io::ErrorKind;

use overlord_core::Error;
use overlord_core::state::StateDir;

use crate::secret_file::ensure_secret;

/// The token in the file, or a new one written there 0600 when the file is missing or empty.
pub fn ensure_api_token(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.api_token_file())
}

/// The first passkey's password: minted 0600 beside the API token.
pub fn ensure_enroll_token(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.web_enroll_token_file())
}

/// Retire the enrollment password once a passkey exists; a missing file is the retired state.
pub fn retire_enroll_token(dir: &StateDir) -> Result<(), Error> {
    match std::fs::remove_file(dir.web_enroll_token_file()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::os::unix::fs::PermissionsExt as _;

    use overlord_core::state::StateDir;

    use super::{ensure_api_token, ensure_enroll_token, retire_enroll_token};

    #[test]
    fn a_token_is_kept_0600_and_an_empty_file_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = StateDir::at(tmp.path());
        std::fs::write(dir.api_token_file(), "").unwrap();
        let token = ensure_api_token(&dir).unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(ensure_api_token(&dir).unwrap(), token);
        let mode = std::fs::metadata(dir.api_token_file())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn retiring_the_enrollment_password_removes_its_file_and_retiring_again_is_no_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = StateDir::at(tmp.path());
        ensure_enroll_token(&dir).unwrap();
        assert!(dir.web_enroll_token_file().exists());
        retire_enroll_token(&dir).unwrap();
        assert!(!dir.web_enroll_token_file().exists());
        retire_enroll_token(&dir).unwrap();
    }
}
