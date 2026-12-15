//! overlordd's side of the spawner ([`super::spawner`]): one connection per request on `<state>/spawner.sock`.

use std::collections::BTreeMap;
use std::io::{self, BufRead as _, BufReader};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use super::wire::{Reply, Request, send_request};

/// The spawner's socket in the state dir.
pub const SOCKET_NAME: &str = "spawner.sock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnerClient {
    socket: PathBuf,
}

/// A child the spawner started: its pid, and the connection its exit comes on.
#[derive(Debug)]
pub struct Started {
    pub pid: u32,
    exit: BufReader<UnixStream>,
}

impl Started {
    /// Blocks until the child exits.
    pub fn wait(mut self) -> io::Result<ExitStatus> {
        match read_reply(&mut self.exit)? {
            Reply::Exited { status } => Ok(ExitStatus::from_raw(status)),
            other => Err(unexpected(&other)),
        }
    }

    /// Resolves when the child exits, on the runtime.
    pub async fn exited(self) -> io::Result<ExitStatus> {
        tokio::task::spawn_blocking(move || self.wait())
            .await
            .map_err(io::Error::other)?
    }
}

fn unexpected(reply: &Reply) -> io::Error {
    match reply {
        Reply::Refused { error } => io::Error::new(io::ErrorKind::PermissionDenied, error.clone()),
        other => io::Error::other(format!("spawner: unexpected answer {other:?}")),
    }
}

fn read_reply(reader: &mut BufReader<UnixStream>) -> io::Result<Reply> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "spawner: the connection closed without an answer (is the spawner running?)",
        ));
    }
    serde_json::from_str(&line).map_err(io::Error::other)
}

impl SpawnerClient {
    pub fn at(socket: impl Into<PathBuf>) -> SpawnerClient {
        SpawnerClient {
            socket: socket.into(),
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    fn connect(&self) -> io::Result<UnixStream> {
        UnixStream::connect(&self.socket).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("spawner at {}: {e}", self.socket.display()),
            )
        })
    }

    /// Start `argv` as `user` on `stdio` (stdin, stdout, stderr).
    pub fn spawn(
        &self,
        user: &str,
        argv: &[String],
        env: &BTreeMap<String, String>,
        cwd: &str,
        group: bool,
        stdio: [OwnedFd; 3],
    ) -> io::Result<Started> {
        let conn = self.connect()?;
        let request = Request::Spawn {
            user: user.to_owned(),
            argv: argv.to_vec(),
            env: env.clone(),
            cwd: cwd.to_owned(),
            group,
        };
        send_request(&conn, &request, &stdio)?;
        // The spawner holds its own copies now; ours must close, or the child's stdin never ends and its stdout never
        // reaches end of file.
        drop(stdio);
        let mut reader = BufReader::new(conn);
        match read_reply(&mut reader)? {
            Reply::Started { pid } => Ok(Started { pid, exit: reader }),
            other => Err(unexpected(&other)),
        }
    }

    fn ask(&self, request: &Request) -> io::Result<bool> {
        let conn = self.connect()?;
        send_request(&conn, request, &[])?;
        match read_reply(&mut BufReader::new(conn))? {
            Reply::Done { ok } => Ok(ok),
            other => Err(unexpected(&other)),
        }
    }

    /// `kill(pid, signal)` (`-pid` with `group`) for a child the spawner started; false when it did not or it is gone.
    pub fn signal(&self, pid: u32, signal: rustix::process::Signal, group: bool) -> bool {
        self.ask(&Request::Signal {
            pid,
            signal: signal.as_raw(),
            group,
        })
        .unwrap_or(false)
    }

    /// SIGKILL every process of the pool user `user`.
    pub fn reap(&self, user: &str) -> io::Result<bool> {
        self.ask(&Request::Reap {
            user: user.to_owned(),
        })
    }
}
