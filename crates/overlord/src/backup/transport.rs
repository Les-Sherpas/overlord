//! Where an archive goes, rsync over ssh to `host:/path`, or a plain local directory.

use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use overlord_core::Exec;
use overlord_core::exec::Call;
use overlord_core::json::{is_js_space, js_trim, slice_utf16};
use sha2::{Digest as _, Sha256};

use super::{Failure, io_at};

pub const SSH: [&str; 5] = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"];
/// One archive's whole transfer, either way.
pub const TRANSFER_TIMEOUT: Duration = Duration::from_mins(15);
/// A remote `ls` or `rm`.
const REMOTE_TIMEOUT: Duration = Duration::from_mins(1);
/// A remote `sha256sum` of one archive.
const CHECKSUM_TIMEOUT: Duration = Duration::from_mins(2);

/// `ssh` with its options, then `rest`.
fn ssh(rest: &[&str]) -> Vec<String> {
    SSH.iter().chain(rest).map(|&s| s.to_owned()).collect()
}

/// rsync over [`SSH`], giving up on a transfer silent for 60 s, then `rest`.
pub fn rsync(rest: &[&str]) -> Vec<String> {
    let shell = SSH.join(" ");
    ["rsync", "-t", "--timeout=60", "-e", shell.as_str()]
        .iter()
        .chain(rest)
        .map(|&s| s.to_owned())
        .collect()
}

/// `host:/path` → `(Some(host), path)`; a plain path (or one whose part before the first `:` holds `/`) →
/// `(None, path)`.
pub fn split_target(value: &str) -> (Option<String>, String) {
    match value.split_once(':') {
        // An empty host is no host (TS's `if (host)`): what follows the `:` is a local path.
        Some(("", path)) => (None, path.to_owned()),
        Some((host, path)) if !host.contains('/') => (Some(host.to_owned()), path.to_owned()),
        _ => (None, value.to_owned()),
    }
}

/// One subprocess whose non-zero exit (a timeout included) is a [`Failure::Backup`] naming the first 300 UTF-16 units
/// of its trimmed stderr, else stdout.
pub fn run(exec: &dyn Exec, argv: Vec<String>, timeout: Duration) -> Result<String, Failure> {
    let call = Call::new(argv).timeout(timeout);
    let ran = exec.run(&call);
    if ran.code != 0 || ran.timed_out {
        let said = if ran.err.is_empty() {
            &ran.out
        } else {
            &ran.err
        };
        return Err(Failure::Backup(format!(
            "{} exited {}: {}",
            call.argv.first().map_or("", String::as_str),
            ran.code,
            slice_utf16(js_trim(said), 300)
        )));
    }
    Ok(ran.out)
}

/// The file's SHA-256, lowercase hex, read in 64-KiB chunks.
pub fn sha256(path: &Path) -> Result<String, Failure> {
    let mut file = std::fs::File::open(path).map_err(|e| io_at(path, &e))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| io_at(path, &e))?;
        if n == 0 {
            break;
        }
        hash.update(buf.get(..n).unwrap_or_default());
    }
    Ok(crate::digest::hex(&hash.finalize()))
}

/// The names in the target directory, in the order `ls -1` or `readdir(3)` gives them.
pub fn list(exec: &dyn Exec, target: &str) -> Result<Vec<String>, Failure> {
    let (host, path) = split_target(target);
    if let Some(host) = host {
        let out = run(
            exec,
            ssh(&[&host, &format!("ls -1 {path}")]),
            REMOTE_TIMEOUT,
        )?;
        return Ok(out
            .split(is_js_space)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect());
    }
    let dir = Path::new(&path);
    std::fs::read_dir(dir)
        .and_then(|entries| {
            entries
                .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect()
        })
        .map_err(|e| io_at(dir, &e))
}

/// Copy `local` into the target, then check the copy's SHA-256 against the local one.
pub fn upload(exec: &dyn Exec, local: &Path, target: &str) -> Result<(), Failure> {
    let (host, path) = split_target(target);
    let name = local
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let local_text = local.to_string_lossy();
    let remote = if let Some(host) = host {
        run(
            exec,
            rsync(&[&local_text, &format!("{host}:{path}/")]),
            TRANSFER_TIMEOUT,
        )?;
        run(
            exec,
            ssh(&[&host, &format!("sha256sum {path}/{name}")]),
            CHECKSUM_TIMEOUT,
        )?
        .split(is_js_space)
        .next()
        .unwrap_or("")
        .to_owned()
    } else {
        let copy = Path::new(&path).join(&name);
        std::fs::copy(local, &copy).map_err(|e| io_at(&copy, &e))?;
        sha256(&copy)?
    };
    if remote != sha256(local)? {
        return Err(Failure::Backup(format!(
            "checksum mismatch on {target}/{name}"
        )));
    }
    Ok(())
}

/// Delete `names` from the target; a name already gone is no error.
pub fn remove(exec: &dyn Exec, target: &str, names: &[String]) -> Result<(), Failure> {
    if names.is_empty() {
        return Ok(());
    }
    let (host, path) = split_target(target);
    if let Some(host) = host {
        let files: Vec<String> = names.iter().map(|n| format!("{path}/{n}")).collect();
        run(
            exec,
            ssh(&[&host, &format!("rm -f -- {}", files.join(" "))]),
            REMOTE_TIMEOUT,
        )?;
        return Ok(());
    }
    for name in names {
        let file = Path::new(&path).join(name);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io_at(&file, &e)),
            _ => {}
        }
    }
    Ok(())
}
