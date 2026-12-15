//! `with_credentials`' command on the central (spec section 5, D6): `/bin/bash -c <command>` in its own process group,
//! in the calling session's directory, with overlordd's environment less the vault's variables
//! ([`overlord_core::env::vault_names`]) plus the filled `env` entries and the paths of the filled `file` entries,
//! written to a fresh 0700 directory removed after; the filled `stdin` on its stdin.
//!
//! Every value joins the [`Cleaner`] before the child starts, and the answer is cleaned: the filled templates are never
//! returned. When the command exits or times out its group gets SIGTERM, then SIGKILL past [`KILL_GRACE`].

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::clean::Cleaner;
use overlord_core::{Env, Error};
use rustix::process::{Pid, Signal};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::template::Template;

/// The first bytes of each stream the answer keeps.
pub const OUTPUT_MAX_BYTES: usize = 1024 * 1024;
/// The default timeout, in seconds.
pub const TIMEOUT_DEFAULT_S: u64 = 300;
/// The longest timeout, in seconds: under omp's 10-minute tool-call deadline.
pub const TIMEOUT_MAX_S: u64 = 540;
/// How long a group gets after SIGTERM before SIGKILL.
pub const KILL_GRACE: Duration = Duration::from_secs(2);
/// How long the output pipes get once the command exited: a background process still holding one is not waited for.
pub const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// One `with_credentials` run, before its values are known: the templates and where it runs.
#[derive(Debug, Clone)]
pub struct Run {
    pub command: String,
    /// `NAME=<template>`: the filled template becomes `$NAME`.
    pub env: Vec<(String, Template)>,
    /// `NAME=<template>`: the filled template goes into a file whose path becomes `$NAME`.
    pub files: Vec<(String, Template)>,
    pub stdin: Option<Template>,
    pub cwd: PathBuf,
    pub timeout: Duration,
    /// The calling session's own Unix user under session isolation: the command runs as it, never as overlordd's.
    pub run_as: Option<RunAs>,
}

/// Who a `with_credentials` command runs as under session isolation, and its area's directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunAs {
    pub user: String,
    /// The area's `home/` (`HOME`).
    pub home: PathBuf,
    /// The area's `tmp/`, group the session user's: where the `file` entries are written, `0640`.
    pub tmp: PathBuf,
}

impl Run {
    /// Every template it fills, `env`, then `file`, then `stdin`.
    pub fn templates(&self) -> impl Iterator<Item = &Template> {
        self.env
            .iter()
            .chain(&self.files)
            .map(|(_, template)| template)
            .chain(self.stdin.as_ref())
    }
}

/// How the command ended, cleaned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ran {
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Debug, Default)]
struct Captured {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Read `pipe` to its end into `into`, keeping its first [`OUTPUT_MAX_BYTES`].
async fn capture(mut pipe: impl AsyncRead + Unpin, into: Arc<Mutex<Captured>>) {
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let n = match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let mut captured = into.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = n.min(OUTPUT_MAX_BYTES.saturating_sub(captured.bytes.len()));
        captured
            .bytes
            .extend_from_slice(chunk.get(..kept).unwrap_or_default());
        if kept < n {
            captured.truncated = true;
        }
    }
}

/// A stream's capture once the command ended, its reader given [`DRAIN_GRACE`].
async fn drained(
    reader: Option<tokio::task::JoinHandle<()>>,
    captured: &Arc<Mutex<Captured>>,
) -> (String, bool) {
    if let Some(mut reader) = reader
        && tokio::time::timeout(DRAIN_GRACE, &mut reader)
            .await
            .is_err()
    {
        reader.abort();
    }
    let captured = std::mem::take(&mut *captured.lock().unwrap_or_else(PoisonError::into_inner));
    (
        String::from_utf8_lossy(&captured.bytes).into_owned(),
        captured.truncated,
    )
}

/// The started command: its pipes, its exit, and how its process group is signalled.
struct Started {
    stdin: Option<Box<dyn AsyncWrite + Send + Unpin>>,
    stdout: Box<dyn AsyncRead + Send + Unpin>,
    stderr: Box<dyn AsyncRead + Send + Unpin>,
    exit: Pin<Box<dyn Future<Output = std::io::Result<ExitStatus>> + Send>>,
    signal_group: Box<dyn Fn(Signal) + Send + Sync>,
}

/// `argv` with exactly `vars`, in `cwd`, leading a process group of its own: as overlordd's user, or as `run_as`'s
/// through the spawner (session isolation).
fn start(
    argv: &[String; 3],
    vars: &BTreeMap<String, String>,
    cwd: &std::path::Path,
    stdin: bool,
    run_as: Option<&RunAs>,
) -> Result<Started, Error> {
    if let Some(run_as) = run_as {
        return start_as(argv, vars, cwd, stdin, run_as);
    }
    let [program, flag, command] = argv;
    let mut child = tokio::process::Command::new(program)
        .arg(flag)
        .arg(command)
        .current_dir(cwd)
        .env_clear()
        .envs(vars)
        .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Error::internal(format!("/bin/bash did not start: {e}")))?;
    let group = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Error::internal("/bin/bash started without its pipes"));
    };
    let stdin: Option<Box<dyn AsyncWrite + Send + Unpin>> = match child.stdin.take() {
        Some(pipe) => Some(Box::new(pipe)),
        None => None,
    };
    Ok(Started {
        stdin,
        stdout: Box::new(stdout),
        stderr: Box::new(stderr),
        exit: Box::pin(async move { child.wait().await }),
        signal_group: Box::new(move |signal| signal_group(group, signal)),
    })
}

#[cfg(target_os = "linux")]
fn start_as(
    argv: &[String; 3],
    vars: &BTreeMap<String, String>,
    cwd: &std::path::Path,
    stdin: bool,
    run_as: &RunAs,
) -> Result<Started, Error> {
    let client = crate::isolation::daemon_spawner().ok_or_else(|| {
        Error::refused(
            "session isolation: no spawner runs: with_credentials cannot run as the session's user",
        )
    })?;
    let internal =
        |e: std::io::Error| Error::internal(format!("with_credentials as {}: {e}", run_as.user));
    let (stdin_r, stdin_w) = std::io::pipe().map_err(internal)?;
    let (stdout_r, stdout_w) = std::io::pipe().map_err(internal)?;
    let (stderr_r, stderr_w) = std::io::pipe().map_err(internal)?;
    let child_stdin: std::os::fd::OwnedFd = if stdin {
        stdin_r.into()
    } else {
        std::fs::File::open("/dev/null").map_err(internal)?.into()
    };
    let started = client
        .spawn(
            &run_as.user,
            argv,
            vars,
            &cwd.to_string_lossy(),
            true,
            [child_stdin, stdout_w.into(), stderr_w.into()],
        )
        .map_err(internal)?;
    let pid = started.pid;
    let stdin: Option<Box<dyn AsyncWrite + Send + Unpin>> = if stdin {
        Some(Box::new(
            tokio::net::unix::pipe::Sender::from_owned_fd(stdin_w.into()).map_err(internal)?,
        ))
    } else {
        None
    };
    let signaller = client.clone();
    Ok(Started {
        stdin,
        stdout: Box::new(
            tokio::net::unix::pipe::Receiver::from_owned_fd(stdout_r.into()).map_err(internal)?,
        ),
        stderr: Box::new(
            tokio::net::unix::pipe::Receiver::from_owned_fd(stderr_r.into()).map_err(internal)?,
        ),
        exit: Box::pin(started.exited()),
        signal_group: Box::new(move |signal| {
            signaller.signal(pid, signal, true);
        }),
    })
}

#[cfg(not(target_os = "linux"))]
fn start_as(
    _argv: &[String; 3],
    _vars: &BTreeMap<String, String>,
    _cwd: &std::path::Path,
    _stdin: bool,
    _run_as: &RunAs,
) -> Result<Started, Error> {
    Err(Error::refused("session isolation runs on Linux only"))
}

/// Signal `group`; one already gone is no error.
fn signal_group(group: Option<Pid>, signal: Signal) {
    if let Some(group) = group
        && let Err(e) = rustix::process::kill_process_group(group, signal)
        && e != rustix::io::Errno::SRCH
    {
        tracing::warn!("with_credentials: signal the group of {group:?}: {e}");
    }
}

/// Add a value to `cleaner`: text as itself; bytes that are not UTF-8 (a binary attachment) by their base64 and their
/// text with each invalid sequence replaced, the forms a command's output can show them in.
pub fn hold(cleaner: &Cleaner, value: &[u8]) {
    if let Ok(text) = std::str::from_utf8(value) {
        cleaner.add(text);
    } else {
        cleaner.add(&String::from_utf8_lossy(value));
        cleaner.add(&STANDARD.encode(value));
    }
}

/// Each `env` entry filled: refused, naming the variable and the ref, when a value is not UTF-8 text or holds a NUL,
/// which no environment variable carries.
fn env_of(run: &Run, values: &BTreeMap<String, Vec<u8>>) -> Result<Vec<(String, String)>, Error> {
    run.env
        .iter()
        .map(|(name, template)| {
            if let Some(binary) = template.refs().find(|r| {
                values
                    .get(*r)
                    .is_some_and(|v| v.contains(&0) || std::str::from_utf8(v).is_err())
            }) {
                return Err(Error::refused(format!(
                    "env {name}: the value of {binary} is binary (not UTF-8 text, or holding a NUL byte), which no environment variable carries: name it in file (or stdin) instead"
                )));
            }
            Ok((
                name.clone(),
                String::from_utf8_lossy(&template.fill(values)).into_owned(),
            ))
        })
        .collect()
}

/// A fresh directory holding each `file` entry, filled byte for byte: the paths, by variable name. `0700`/`0600`;
/// `0750`/`0640` in a session's area (`shared`), whose setgid `tmp/` gives them the session user's group alone.
fn write_files(
    run: &Run,
    values: &BTreeMap<String, Vec<u8>>,
    tmp: &std::path::Path,
    shared: bool,
) -> Result<(tempfile::TempDir, Vec<(String, String)>), Error> {
    let (dir_mode, file_mode) = if shared {
        (0o750, 0o640)
    } else {
        (0o700, 0o600)
    };
    let dir = tempfile::Builder::new()
        .prefix("overlord-credentials-")
        .tempdir_in(tmp)
        .map_err(|e| Error::io(tmp, &e))?;
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(dir_mode))
        .map_err(|e| Error::io(dir.path(), &e))?;
    let mut paths = Vec::with_capacity(run.files.len());
    for (index, (name, template)) in run.files.iter().enumerate() {
        let path = dir.path().join(format!("{index}-{name}"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(file_mode)
            .open(&path)
            .map_err(|e| Error::io(&path, &e))?;
        file.write_all(&template.fill(values))
            .map_err(|e| Error::io(&path, &e))?;
        paths.push((name.clone(), path.to_string_lossy().into_owned()));
    }
    Ok((dir, paths))
}

/// Run `run` with `values` (each ref's bytes) filled: its outcome, cleaned. Every value joins `cleaner` first; `base`
/// is overlordd's environment, the vault's variables taken out. `file` and `stdin` get a value's bytes as they are;
/// `env` refuses one that is not text. Refused when `cwd` is no directory; an error when the shell does not start.
pub async fn run(
    run: &Run,
    values: &BTreeMap<String, Vec<u8>>,
    base: &Env,
    cleaner: &Cleaner,
) -> Result<Ran, Error> {
    for value in values.values() {
        hold(cleaner, value);
    }
    if !run.cwd.is_dir() {
        return Err(Error::refused(format!(
            "cwd {} is not a directory on the central",
            run.cwd.display()
        )));
    }
    let env = env_of(run, values)?;
    let tmp = run
        .run_as
        .as_ref()
        .map_or_else(|| base.tmpdir(), |r| r.tmp.clone());
    let (dir, paths) = write_files(run, values, &tmp, run.run_as.is_some())?;
    let stripped = overlord_core::env::vault_names(base);
    let mut vars: BTreeMap<String, String> = base
        .vars()
        .filter(|(name, _)| !stripped.iter().any(|s| s == name))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    if let Some(run_as) = &run.run_as {
        for name in [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "GH_CONFIG_DIR",
            overlord_core::exec::CODE_GIT_VAR,
        ] {
            vars.remove(name);
        }
        let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
        vars.insert("HOME".to_owned(), text(&run_as.home));
        vars.insert("USER".to_owned(), run_as.user.clone());
        vars.insert("LOGNAME".to_owned(), run_as.user.clone());
        for name in ["TMPDIR", "TMP", "TEMP"] {
            vars.insert(name.to_owned(), text(&run_as.tmp));
        }
    }
    vars.extend(env);
    vars.extend(paths);
    let argv = ["/bin/bash".to_owned(), "-c".to_owned(), run.command.clone()];
    let mut child = start(
        &argv,
        &vars,
        &run.cwd,
        run.stdin.is_some(),
        run.run_as.as_ref(),
    )?;
    if let (Some(template), Some(mut stdin)) = (&run.stdin, child.stdin.take()) {
        let bytes = template.fill(values);
        // Its own task: a command that does not read its stdin must not hold the run.
        tokio::spawn(async move {
            let _ = stdin.write_all(&bytes).await;
        });
    }
    let (out, err) = (
        Arc::new(Mutex::new(Captured::default())),
        Arc::new(Mutex::new(Captured::default())),
    );
    let out_reader = Some(tokio::spawn(capture(child.stdout, Arc::clone(&out))));
    let err_reader = Some(tokio::spawn(capture(child.stderr, Arc::clone(&err))));
    let ended = tokio::time::timeout(run.timeout, &mut child.exit).await;
    (child.signal_group)(Signal::TERM);
    let (status, timed_out) = if let Ok(status) = ended {
        (status, false)
    } else {
        let status = if let Ok(status) = tokio::time::timeout(KILL_GRACE, &mut child.exit).await {
            status
        } else {
            (child.signal_group)(Signal::KILL);
            (&mut child.exit).await
        };
        (status, true)
    };
    let (stdout, stdout_truncated) = drained(out_reader, &out).await;
    let (stderr, stderr_truncated) = drained(err_reader, &err).await;
    // What of its group ignored the SIGTERM is stopped now.
    (child.signal_group)(Signal::KILL);
    drop(dir);
    let (exit_code, signal) = match status {
        Ok(status) => (status.code(), status.signal()),
        Err(e) => {
            tracing::warn!("with_credentials: its exit was not read: {e}");
            (None, None)
        }
    };
    Ok(Ran {
        exit_code,
        signal,
        timed_out,
        stdout: cleaner.clean(&stdout),
        stderr: cleaner.clean(&stderr),
        stdout_truncated,
        stderr_truncated,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use overlord_core::Env;
    use overlord_core::clean::Cleaner;

    use super::{Run, run};
    use crate::vault::template::Template;

    const TOKEN: &str = "tok-0123456789-secret";
    const PASSWORD: &str = "pw-abcdefghijkl";

    fn values() -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([
            ("op://V/I/token".to_owned(), TOKEN.as_bytes().to_vec()),
            ("op://V/I/pw".to_owned(), PASSWORD.as_bytes().to_vec()),
        ])
    }

    fn base(tmp: &std::path::Path) -> Env {
        Env::empty()
            .with("PATH", "/usr/bin:/bin")
            .with("TMPDIR", tmp.to_string_lossy())
            .with("BW_SESSION", "the-node-s-session-never-here")
            .with("OP_SESSION_abc", "never-here-either")
            .with("KEEP", "kept")
    }

    fn a_run(command: &str, cwd: &std::path::Path) -> Run {
        Run {
            command: command.to_owned(),
            env: vec![(
                "GH_TOKEN".to_owned(),
                Template::of_value("op://V/I/token").unwrap(),
            )],
            files: vec![(
                "NETRC".to_owned(),
                Template::parse("password {{op://V/I/pw}}\n").unwrap(),
            )],
            stdin: Some(Template::parse("{{op://V/I/pw}}").unwrap()),
            cwd: cwd.to_path_buf(),
            timeout: Duration::from_secs(20),
            run_as: None,
        }
    }

    #[tokio::test]
    async fn values_reach_env_file_and_stdin_and_the_answer_is_cleaned() {
        let tmp = tempfile::tempdir().unwrap();
        let cleaner = Cleaner::new();
        let command = r#"echo "env=$GH_TOKEN"; echo "file=$(cat "$NETRC")"; echo "path=$NETRC"; read -r line; echo "stdin=$line"; echo "keep=$KEEP bw=${BW_SESSION:-none} op=${OP_SESSION_abc:-none}"; pwd; echo "$GH_TOKEN" >&2"#;
        let ran = run(
            &a_run(command, tmp.path()),
            &values(),
            &base(tmp.path()),
            &cleaner,
        )
        .await
        .unwrap();
        assert_eq!(ran.exit_code, Some(0), "{ran:?}");
        assert!(cleaner.active());
        assert!(ran.stdout.contains("env=[secret]"), "{}", ran.stdout);
        assert!(
            ran.stdout.contains("file=password [secret]"),
            "{}",
            ran.stdout
        );
        assert!(ran.stdout.contains("stdin=[secret]"), "{}", ran.stdout);
        assert!(
            ran.stdout.contains("keep=kept bw=none op=none"),
            "{}",
            ran.stdout
        );
        assert!(
            ran.stdout
                .contains(&tmp.path().to_string_lossy().into_owned())
        );
        assert_eq!(ran.stderr, "[secret]\n");
        assert!(!ran.stdout.contains(TOKEN) && !ran.stdout.contains(PASSWORD));
        let path = ran
            .stdout
            .lines()
            .find_map(|l| l.strip_prefix("path="))
            .unwrap()
            .to_owned();
        assert!(
            !std::path::Path::new(&path).exists(),
            "the file is gone after: {path}"
        );
        assert!(
            !std::path::Path::new(&path).parent().unwrap().exists(),
            "and its directory"
        );
    }

    #[tokio::test]
    async fn a_binary_value_reaches_file_and_stdin_byte_exact_and_env_refuses_it() {
        let tmp = tempfile::tempdir().unwrap();
        let every_byte: Vec<u8> = (0..=255).collect();
        let values = BTreeMap::from([("op://V/I/p12".to_owned(), every_byte.clone())]);
        let out = tmp.path().join("copied");
        let binary = Run {
            command: format!(
                r#"cp "$P12" "{0}.file"; cat > "{0}.stdin"; cat "$P12"; base64 < "$P12" | tr -d '\n'"#,
                out.display()
            ),
            env: Vec::new(),
            files: vec![(
                "P12".to_owned(),
                Template::of_value("op://V/I/p12").unwrap(),
            )],
            stdin: Some(Template::parse("{{op://V/I/p12}}").unwrap()),
            cwd: tmp.path().to_path_buf(),
            timeout: Duration::from_secs(20),
            run_as: None,
        };
        let cleaner = Cleaner::new();
        let ran = run(&binary, &values, &base(tmp.path()), &cleaner)
            .await
            .unwrap();
        assert_eq!(ran.exit_code, Some(0), "{ran:?}");
        for copy in ["file", "stdin"] {
            assert_eq!(
                std::fs::read(out.with_extension(copy)).unwrap(),
                every_byte,
                "{copy}: every byte 0x00-0xff as it was"
            );
        }
        assert_eq!(
            ran.stdout, "[secret][secret]",
            "the value printed raw and in base64 is masked"
        );

        let mut in_env = binary;
        in_env.env = vec![(
            "P12".to_owned(),
            Template::of_value("op://V/I/p12").unwrap(),
        )];
        let refused = run(&in_env, &values, &base(tmp.path()), &Cleaner::new())
            .await
            .unwrap_err();
        assert!(
            refused
                .message()
                .contains("env P12: the value of op://V/I/p12 is binary"),
            "{refused:?}"
        );
        let nul = BTreeMap::from([("op://V/I/p12".to_owned(), b"a\0b".to_vec())]);
        assert!(
            run(&in_env, &nul, &base(tmp.path()), &Cleaner::new())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_timeout_stops_the_group_and_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let mut slow = a_run("sleep 30", tmp.path());
        slow.timeout = Duration::from_millis(200);
        let ran = run(&slow, &values(), &base(tmp.path()), &Cleaner::new())
            .await
            .unwrap();
        assert!(ran.timed_out);
        assert_eq!(ran.signal, Some(15));
    }

    #[tokio::test]
    async fn a_cwd_that_is_no_directory_is_refused_after_the_values_joined_the_cleaner() {
        let tmp = tempfile::tempdir().unwrap();
        let cleaner = Cleaner::new();
        let refused = run(
            &a_run("true", &tmp.path().join("missing")),
            &values(),
            &base(tmp.path()),
            &cleaner,
        )
        .await
        .unwrap_err();
        assert!(
            refused.message().contains("is not a directory"),
            "{refused:?}"
        );
        assert!(cleaner.holds_value(TOKEN));
    }
}
