//! The API's bearer token and the first passkey's enrollment password, each one 0600 file under the state dir,
//! written whole to a temp file and renamed over the path.

use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use overlord_core::Error;
use overlord_core::state::StateDir;

use crate::digest::{hex, random_bytes};

/// The secret in `path`, or a new one when the file is missing or empty.
fn ensure_secret(path: &Path) -> Result<String, Error> {
    match std::fs::read_to_string(path) {
        Ok(held) if !held.trim().is_empty() => return Ok(held.trim().to_owned()),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let secret = hex(&random_bytes(32)?);
    let tmp = path.with_file_name(format!(
        "{}.{}.tmp",
        path.file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned()),
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(secret.as_bytes())?;
    drop(file);
    std::fs::rename(&tmp, path)?;
    Ok(secret)
}

/// The token in the file, or a new one written there 0600 when the file is missing or empty.
pub fn ensure_api_token(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.api_token_file())
}

/// The key the server browser's session proofs are signed with: 0600, minted on first use.
pub fn ensure_browser_key(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.browser_key_file())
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
