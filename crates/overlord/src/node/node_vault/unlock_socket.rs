//! The central vault node's unlock socket (design art-kteplztg §3c, F2): `overlord daemon --node <central> --vault-only
//! --vault-unlock-socket <path>` listens on a Unix socket, mode 0600, in a directory only its account reaches. The SSH
//! login's forced command (ticket vault-central-ssh) connects and writes one line of JSON,
//! `{"provider":"1password"|"bitwarden","duration_s":N,"password":"…"}\n`; the node answers one line,
//! `{"ok":true,"until":<epoch seconds>}` or `{"ok":false,"error":"<code>","message":"…"}`, and closes. Codes:
//! `bad_request`, `duration`, `provider_unavailable`, `sign_in_failed`, `busy`, `already_open`, `forbidden` (a peer of
//! another uid). The window then opens `via: ssh` and the central learns it unprompted ([`NodeVault::open_from_ssh`]).
//!
//! The password lives in one [`Secret`] from the line it is parsed out of to the sign-in; no answer, log line or
//! error text carries it, not even a JSON error (whose text can quote the input).

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_node_proto::vault::Provider;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};

use super::NodeVault;
use super::secret::Secret;

/// The longest request line, in bytes.
const LINE_MAX: u64 = 64 * 1024;
/// How long a client has to send its line.
const READ_WITHIN: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    provider: String,
    duration_s: u32,
    password: String,
}

fn failed(code: &str, message: &str) -> String {
    json!({"ok": false, "error": code, "message": message}).to_string()
}

/// The answer line (without its newline) to one request line.
pub async fn answer_line(vault: &Arc<NodeVault>, line: &[u8]) -> String {
    let Ok(request) = serde_json::from_slice::<Request>(line) else {
        return failed(
            "bad_request",
            "one line of JSON: {\"provider\":\"1password\"|\"bitwarden\",\"duration_s\":N,\"password\":\"…\"}",
        );
    };
    let Request {
        provider,
        duration_s,
        password,
    } = request;
    let password = Secret::new(password);
    let Some(provider) = Provider::parse(&provider) else {
        return failed("bad_request", "provider is 1password or bitwarden");
    };
    match vault.open_from_ssh(provider, duration_s, password).await {
        #[allow(
            clippy::as_conversions,
            clippy::cast_possible_truncation,
            reason = "an epoch second fits an i64; the client reads whole seconds"
        )]
        Ok(until) => json!({"ok": true, "until": until.floor() as i64}).to_string(),
        Err(why) => failed(why.code, &why.message),
    }
}

async fn serve_one(vault: Arc<NodeVault>, stream: UnixStream) {
    let own = rustix::process::getuid().as_raw();
    let peer = stream.peer_cred().ok().map(|cred| cred.uid());
    let (read, mut write) = stream.into_split();
    let reply = if peer == Some(own) {
        let mut line = Vec::new();
        let mut reader = BufReader::new(read.take(LINE_MAX));
        match tokio::time::timeout(READ_WITHIN, reader.read_until(b'\n', &mut line)).await {
            Ok(Ok(_)) if line.ends_with(b"\n") => answer_line(&vault, line.trim_ascii_end()).await,
            Ok(Ok(_)) => failed("bad_request", "no newline-terminated line within 64 KiB"),
            Ok(Err(_)) | Err(_) => failed("bad_request", "no request line within 30 s"),
        }
    } else {
        tracing::warn!("node vault: the unlock socket refused a peer of uid {peer:?}");
        failed("forbidden", "only the vault node's own account may unlock")
    };
    // The line held the password: it goes with the buffer, here.
    let _ = write.write_all(format!("{reply}\n").as_bytes()).await;
    let _ = write.shutdown().await;
}

/// Bind `path` (a stale socket there is replaced), mode 0600.
pub fn bind(path: &Path) -> Result<UnixListener, Error> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Error::internal(format!(
                "the unlock socket {}: {e}",
                path.display()
            )));
        }
    }
    let listener = UnixListener::bind(path).map_err(|e| {
        Error::refused(format!(
            "the unlock socket {} cannot be bound: {e}",
            path.display()
        ))
    })?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| Error::internal(format!("chmod 0600 {}: {e}", path.display())))?;
    Ok(listener)
}

/// Answer every connection on `listener`, each in its own task, for ever: the vault node spawns it.
pub async fn serve(listener: UnixListener, path: PathBuf, vault: Arc<NodeVault>) {
    tracing::info!(
        "node vault: the unlock socket listens on {}",
        path.display()
    );
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(serve_one(Arc::clone(&vault), stream));
            }
            Err(e) => {
                tracing::warn!("node vault: the unlock socket: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
