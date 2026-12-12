//! `<state>/lavish/runtime.json`: what `overlord doctor --host` (a command that runs outside overlordd) knows of overlordd's
//! lavish server. `runtime` writes it at a ready start and when the server keeps failing, and clears it at an exit.

use std::io::Write as _;
use std::path::PathBuf;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use serde::{Deserialize, Serialize};

use crate::processes::host::alive;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Running {
        version: String,
        port: u16,
        pid: u32,
        started_ts: f64,
    },
    /// Three starts in a row ended within a minute: `ensure` refuses until `until`.
    Failing { why: String, until: f64 },
}

fn file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.path().join("lavish/runtime.json"))
}

pub fn write(env: &Env, status: &Status) -> Result<(), Error> {
    let path = file(env)?;
    let dir = path
        .parent()
        .ok_or_else(|| Error::internal(format!("{} has no folder", path.display())))?;
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string(status).map_err(Error::internal)?;
    // Renamed into place from the same folder: the doctor reads the old file or the new one, never half of one.
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    temp.persist(&path).map_err(|e| Error::from(e.error))?;
    Ok(())
}

pub fn read(env: &Env) -> Option<Status> {
    let text = std::fs::read_to_string(file(env).ok()?).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn clear(env: &Env) {
    if let Ok(path) = file(env) {
        let _ = std::fs::remove_file(path);
    }
}

/// The doctor's `lavish:` line: `stopped (starts on demand)`, `running <version> on 127.0.0.1:<port>, pid <pid>`, or
/// `failing: <why>`. A file whose process is gone, or whose refusal has lapsed, reads as stopped.
pub fn line(env: &Env, now: f64) -> String {
    match read(env) {
        Some(Status::Running {
            version, port, pid, ..
        }) if alive(pid) => {
            format!("running {version} on 127.0.0.1:{port}, pid {pid}")
        }
        Some(Status::Failing { why, until }) if until > now => format!("failing: {why}"),
        _ => "stopped (starts on demand)".to_owned(),
    }
}
