//! A 0600 secret file under the state dir, minted on first use: written whole to a temp file and renamed over the path.

use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use overlord_core::Error;

use crate::digest::{hex, random_bytes};

/// The secret in `path`, or a new one when the file is missing or empty.
pub fn ensure_secret(path: &Path) -> Result<String, Error> {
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
