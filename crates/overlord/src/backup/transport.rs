//! Where an archive goes, rsync over ssh to `host:/path`, or a plain local directory.

use std::ffi::OsStr;
use std::fmt::Display;
use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use overlord_core::Exec;
use overlord_core::exec::Call;
use overlord_core::json::{js_trim, slice_utf16};
use sha2::{Digest as _, Sha256};

use super::{Failure, io_at};

pub const SSH: [&str; 5] = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"];
/// One archive's whole transfer, either way.
pub const TRANSFER_TIMEOUT: Duration = Duration::from_mins(15);
/// A remote directory or file operation, excluding transfer and checksum.
const REMOTE_TIMEOUT: Duration = Duration::from_mins(1);
/// A remote `sha256sum` of one archive.
const CHECKSUM_TIMEOUT: Duration = Duration::from_mins(2);

/// Staging entries are private to one upload and do not match an archive name.
const STAGE_PREFIX: &str = ".overlord-upload.";

fn remote(
    exec: &dyn Exec,
    host: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, Failure> {
    // SSH joins the command arguments into shell text. Quote the remote argv before sending it.
    let command = shlex::try_join(args.iter().copied()).map_err(remote_path_error)?;
    let ssh_command = SSH
        .into_iter()
        .chain(["--", host, &command])
        .map(str::to_owned)
        .collect();
    run(exec, ssh_command, timeout)
}

fn remote_path_error(error: shlex::QuoteError) -> Failure {
    Failure::Backup(format!("invalid remote backup path: {error}"))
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
    run_call(exec, &Call::new(argv).timeout(timeout))
}

fn run_call(exec: &dyn Exec, call: &Call) -> Result<String, Failure> {
    let ran = exec.run(call);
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
        let out = remote(exec, &host, &["ls", "-1", "--", &path], REMOTE_TIMEOUT)?;
        return Ok(out.lines().map(str::to_owned).collect());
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

/// Stage `local` in the target directory and publish it only after verifying its SHA-256, without replacing an archive.
pub fn upload(exec: &dyn Exec, local: &Path, target: &str) -> Result<(), Failure> {
    let (host, path) = split_target(target);
    let dir = Path::new(&path);
    let name = local
        .file_name()
        .ok_or_else(|| Failure::Backup(format!("no archive filename: {}", local.display())))?;
    let expected = sha256(local)?;
    if let Some(host) = host {
        upload_remote(exec, local, &host, dir, name, &expected)
    } else {
        upload_local(local, dir, name, &expected)
    }
}

fn verify_checksum(expected: &str, actual: &str, destination: impl Display) -> Result<(), Failure> {
    if actual != expected {
        return Err(Failure::Backup(format!(
            "checksum mismatch on {destination}"
        )));
    }
    Ok(())
}

fn upload_local(local: &Path, dir: &Path, name: &OsStr, expected: &str) -> Result<(), Failure> {
    let staged = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempfile_in(dir)
        .map_err(|e| io_at(dir, &e))?;
    let copy = staged.path();
    std::fs::copy(local, copy).map_err(|e| io_at(copy, &e))?;
    let destination = dir.join(name);
    verify_checksum(expected, &sha256(copy)?, destination.display())?;
    staged
        .persist_noclobber(&destination)
        .map_err(|e| io_at(&destination, &e.error))?;
    Ok(())
}

fn upload_remote(
    exec: &dyn Exec,
    local: &Path,
    host: &str,
    dir: &Path,
    name: &OsStr,
    expected: &str,
) -> Result<(), Failure> {
    // A first transfer used to let rsync create the destination directory itself.
    remote(
        exec,
        host,
        &["mkdir", "-p", "--", &dir.to_string_lossy()],
        REMOTE_TIMEOUT,
    )?;
    let template = dir.join(format!("{STAGE_PREFIX}XXXXXXXX"));
    let stage = remote(
        exec,
        host,
        &["mktemp", "-d", "--", &template.to_string_lossy()],
        REMOTE_TIMEOUT,
    )?;
    let stage = stage.trim_end_matches('\n');
    let stage_dir = Path::new(stage);
    let valid_stage = stage_dir
        .strip_prefix(dir)
        .ok()
        .and_then(Path::to_str)
        .and_then(|name| name.strip_prefix(STAGE_PREFIX))
        .is_some_and(|suffix| {
            suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
        });
    if !valid_stage {
        return Err(Failure::Backup(format!(
            "mktemp did not return a backup staging directory on {host}:{}",
            dir.display()
        )));
    }

    let result = copy_and_publish_remote(
        exec,
        local,
        host,
        &stage_dir.join("archive"),
        &dir.join(name),
        expected,
    );
    if let Err(error) = remote(exec, host, &["rm", "-rf", "--", stage], REMOTE_TIMEOUT) {
        // Cleanup cannot undo a publish, and a leftover staging directory is invisible to retention.
        tracing::warn!(
            "backup: could not remove {host}:{stage}: {}",
            error.message()
        );
    }
    result
}

fn copy_and_publish_remote(
    exec: &dyn Exec,
    local: &Path,
    host: &str,
    staged: &Path,
    destination: &Path,
    expected: &str,
) -> Result<(), Failure> {
    let staged = staged.to_string_lossy();
    let path = shlex::try_quote(&staged).map_err(remote_path_error)?;
    let dest = format!("{host}:{path}");
    // Use the same quoting for older clients (including macOS openrsync) and modern rsync.
    // These variables affect only this push, not downloads.
    let transfer = Call::new(rsync(&["--", &local.to_string_lossy(), &dest]))
        .env_add("RSYNC_OLD_ARGS", "1")
        .env_add("RSYNC_PROTECT_ARGS", "0")
        .timeout(TRANSFER_TIMEOUT);
    run_call(exec, &transfer)?;
    let checksum = remote(exec, host, &["sha256sum", "--", &staged], CHECKSUM_TIMEOUT)?;
    // GNU sha256sum prefixes its digest with '\' when escaping the displayed filename.
    let actual = checksum
        .strip_prefix('\\')
        .unwrap_or(&checksum)
        .split_ascii_whitespace()
        .next()
        .unwrap_or_default();
    verify_checksum(
        expected,
        actual,
        format_args!("{host}:{}", destination.display()),
    )?;
    // Unlike `ln`, `link` uses the destination verbatim, even when it is an existing directory.
    remote(
        exec,
        host,
        &["link", "--", &staged, &destination.to_string_lossy()],
        REMOTE_TIMEOUT,
    )?;
    Ok(())
}

/// Delete `names` from the target; a name already gone is no error.
pub fn remove(exec: &dyn Exec, target: &str, names: &[String]) -> Result<(), Failure> {
    if names.is_empty() {
        return Ok(());
    }
    let (host, path) = split_target(target);
    if let Some(host) = host {
        let paths: Vec<_> = names.iter().map(|name| format!("{path}/{name}")).collect();
        let args: Vec<_> = ["rm", "-f", "--"]
            .into_iter()
            .chain(paths.iter().map(String::as_str))
            .collect();
        remote(exec, &host, &args, REMOTE_TIMEOUT)?;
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

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::*;

    #[test]
    fn refuses_a_local_staged_copy_whose_sha256_differs() -> io::Result<()> {
        let source = tempfile::tempdir()?;
        let target = tempfile::tempdir()?;
        let name = OsStr::new("overlord-20260101T010000Z.tar.gz.age");
        let archive = source.path().join(name);
        fs::write(&archive, b"expected bytes")?;
        let expected = sha256(&archive).map_err(io::Error::other)?;
        fs::write(&archive, b"different bytes")?;
        let previous = target.path().join("overlord-20260101T000000Z.tar.gz.age");
        fs::write(&previous, b"previous backup")?;

        assert_eq!(
            upload_local(&archive, target.path(), name, &expected),
            Err(Failure::Backup(format!(
                "checksum mismatch on {}",
                target.path().join(name).display()
            )))
        );
        let entries = fs::read_dir(target.path())?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        assert_eq!(entries.as_slice(), std::slice::from_ref(&previous));
        assert_eq!(fs::read(previous)?, b"previous backup");
        Ok(())
    }
}
