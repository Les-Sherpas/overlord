//! The API's bearer token, one [`ensure_secret`] file under the state dir.

use overlord_core::Error;
use overlord_core::state::StateDir;

use crate::secret_file::ensure_secret;

/// The token in the file, or a new one written there 0600 when the file is missing or empty.
pub fn ensure_api_token(dir: &StateDir) -> Result<String, Error> {
    ensure_secret(&dir.api_token_file())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::os::unix::fs::PermissionsExt as _;

    use overlord_core::state::StateDir;

    use super::ensure_api_token;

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
}
