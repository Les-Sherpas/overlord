//! The processing queue's directory, `<state dir>/processes`.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use overlord_core::state::open_lock_file;
use serde::{Deserialize, Serialize};

use super::load::{Load, load_of};

/// A heartbeat older than this means no overlordd admits. A new caller runs directly; an enrolled caller claims first.
pub const FRESH_MS: f64 = 30_000.0;
/// The longest command a request carries, in UTF-16 code units.
pub const MAX_COMMAND: usize = 8192;

/// Whether `command` is past [`MAX_COMMAND`]: the one measure the runner refuses by and the pass reads requests by.
pub fn command_too_long(command: &str) -> bool {
    command.encode_utf16().count() > MAX_COMMAND
}

const REQUEST_SUFFIX: &str = ".request.json";
const SIDES: [&str; 6] = [
    ".admit", ".cancel", ".done", ".untrack", ".output", ".sample",
];

pub fn processes_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("processes")
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(rename = "agent")]
    pub session: Option<String>,
    /// When it was asked, epoch ms on overlordd's clock ([`Request::at_s`] in seconds).
    pub at: f64,
    pub command: String,
    pub cwd: String,
    pub pid: u32,
    /// The service's port, when known (declared by its runner, or parsed from the command).
    #[serde(default)]
    pub port: Option<u16>,
    /// A long-lived process (a dev server, a watcher): exempt from the pool, shown in the Services group, and its
    /// own group to be stopped and reaped, never to hold a slot.
    #[serde(default)]
    pub service: bool,
    /// The ticket the service serves, when its runner resolved one: closed, the service is reaped.
    #[serde(default)]
    pub ticket: Option<String>,
    pub workspace: String,
    /// What becomes of the service when its session moves to another machine (`restart`, `stop` or `none`, as
    /// `node::r#move::OnMove` reads it); none declared is `restart`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_move: Option<String>,
    /// This runner obtains a daemon permit before dispatch, including when a previously enabled queue goes off.
    #[serde(default)]
    pub claim_dispatch: bool,
}

/// The price the pass charged, and when it admitted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Admit {
    /// When it admitted, epoch ms on overlordd's clock ([`Admit::at_s`] in seconds).
    pub at: f64,
    pub by: Option<super::load::Ranked>,
    pub load: Load,
}

/// The pass's mark: when it last ran, whether it admits by the pool, how many sessions it counted, and the host's load
/// it counted, which the panel reads so it shows the numbers the queue admits by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heartbeat {
    #[serde(rename = "agents")]
    pub sessions: f64,
    /// When the pass last ran, epoch ms.
    #[serde(rename = "at")]
    pub at_ms: f64,
    pub enabled: bool,
    /// Absent from an older overlordd's heartbeat: unsampled.
    #[serde(default)]
    pub host: super::measure::HostLoad,
}

/// Who stopped tracking a request and when (`<id>.untrack`): the pool stops charging it, and the row moves to the
/// untracked group, but the process keeps whatever it was doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Untrack {
    /// When it was untracked, epoch ms.
    pub at: f64,
    pub by: String,
}

/// One request as the directory holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: String,
    pub request: Request,
    pub admit: Option<Admit>,
    pub cancelled: bool,
    pub done: bool,
    pub untracked: Option<Untrack>,
}

/// A side file with no request beside it, and its age.
#[derive(Debug, Clone, PartialEq)]
pub struct Orphan {
    pub name: String,
    pub mtime_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListedDir {
    pub requests: Vec<Listed>,
    pub orphans: Vec<Orphan>,
}

fn parsed<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn parse_request(path: &Path) -> Option<Request> {
    let req: Request = parsed(path)?;
    if command_too_long(&req.command) {
        return None;
    }
    Some(req)
}

/// Every request (half-written, foreign and unparsable files skipped), and the side files no request owns.
pub fn list_requests(dir: &Path) -> ListedDir {
    let Ok(entries) = fs::read_dir(dir) else {
        return ListedDir::default();
    };
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let present: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let mut requests = Vec::new();
    for name in &names {
        let Some(id) = name.strip_suffix(REQUEST_SUFFIX) else {
            continue;
        };
        if !valid_id(id) {
            continue;
        }
        let Some(request) = parse_request(&dir.join(name)) else {
            continue;
        };
        let admit = if present.contains(format!("{id}.admit").as_str()) {
            parsed(&dir.join(format!("{id}.admit")))
        } else {
            None
        };
        let untracked = if present.contains(format!("{id}.untrack").as_str()) {
            parsed(&dir.join(format!("{id}.untrack")))
        } else {
            None
        };
        requests.push(Listed {
            id: id.to_owned(),
            request,
            admit,
            cancelled: present.contains(format!("{id}.cancel").as_str()),
            done: present.contains(format!("{id}.done").as_str()),
            untracked,
        });
    }
    let mut orphans = Vec::new();
    for name in &names {
        let side = SIDES.iter().copied().find(|s| name.ends_with(s));
        let torn = name.starts_with('.') && name.strip_suffix(".tmp").is_some();
        let owned = side.is_some_and(|s| {
            let base = &name[..name.len() - s.len()];
            present.contains(format!("{base}{REQUEST_SUFFIX}").as_str())
        });
        if !torn && (side.is_none() || owned) {
            continue;
        }
        if let Ok(meta) = fs::metadata(dir.join(name))
            && let Ok(mtime) = meta.modified()
            && let Ok(dur) = mtime.duration_since(UNIX_EPOCH)
        {
            orphans.push(Orphan {
                name: name.clone(),
                mtime_ms: dur.as_secs_f64() * 1000.0,
            });
        }
    }
    ListedDir { requests, orphans }
}

fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

fn write_atomic(dir: &Path, name: &str, body: &[u8]) -> std::io::Result<()> {
    ensure_dir(dir)?;
    crate::atomic_file::write(&dir.join(name), body, Some(0o600))
}

/// Shared across daemon handlers and filesystem runners. Never unlink the lock file during queue cleanup.
fn admission_file(dir: &Path) -> std::io::Result<fs::File> {
    ensure_dir(dir)?;
    open_lock_file(&dir.join("admission.lock")).map_err(std::io::Error::other)
}

fn lock_admission(dir: &Path) -> std::io::Result<AdmissionLock<'_>> {
    let file = admission_file(dir)?;
    file.lock()?;
    Ok(AdmissionLock { dir, _file: file })
}

/// The periodic pass defers contested work rather than keeping the runtime alive while a runner holds the lock.
pub(super) fn try_admission_lock(dir: &Path) -> std::io::Result<Option<AdmissionLock<'_>>> {
    let file = admission_file(dir)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(AdmissionLock { dir, _file: file })),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

pub(super) struct AdmissionLock<'a> {
    dir: &'a Path,
    _file: fs::File,
}

impl AdmissionLock<'_> {
    /// `false` means another decision already won; do not extend the stale FIFO prefix.
    pub(super) fn admit(&self, id: &str, admit: &Admit) -> std::io::Result<bool> {
        let dir = self.dir;
        if read_request(dir, id).is_none() || is_admitted(dir, id) || is_finished(dir, id) {
            return Ok(false);
        }
        write_json(dir, &format!("{id}.admit"), admit)?;
        Ok(true)
    }

    /// Remove the request before touching its permit, so another claimant cannot reopen the decision.
    pub(super) fn remove(&self, id: &str) -> std::io::Result<()> {
        remove_if_present(&self.dir.join(format!("{id}{REQUEST_SUFFIX}")))?;
        for suffix in SIDES {
            remove_if_present(&self.dir.join(format!("{id}{suffix}")))?;
        }
        Ok(())
    }
}

fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> std::io::Result<()> {
    write_atomic(dir, name, &serde_json::to_vec(value)?)
}

/// Queue a request: whole or not at all, since the pass lists `*.request.json` only. A failed write is the caller's
/// to report.
pub fn write_request(dir: &Path, id: &str, request: &Request) -> std::io::Result<()> {
    let _guard = lock_admission(dir)?;
    write_json(dir, &format!("{id}{REQUEST_SUFFIX}"), request)
}

/// The request `id`, or `None` when there is none (or it does not parse).
pub fn read_request(dir: &Path, id: &str) -> Option<Request> {
    parse_request(&dir.join(format!("{id}{REQUEST_SUFFIX}")))
}

/// The port a command names in an assignment, for the Services group's "port if known": `FAKE_WEB_PORT=5274`,
/// `PORT=8080`. `WEB_PORT` wins over any other `*PORT`; a `*PORT` assignment wins over a bare `PORT`; the first found
/// otherwise. `0` is never a port.
pub fn port_of(command: &str) -> Option<u16> {
    let parse = |word: &str| -> Option<(u16, u8)> {
        // Preference: WEB_PORT 3, any other *_PORT 2, bare PORT 1.
        let (name, value) = word.split_once('=')?;
        let rank = if name == "WEB_PORT" {
            3
        } else if name == "PORT" {
            1
        } else if name.ends_with("PORT") {
            2
        } else {
            return None;
        };
        let port = value.parse::<u16>().ok().filter(|p| *p != 0)?;
        Some((port, rank))
    };
    command
        .split_whitespace()
        .filter_map(parse)
        .max_by_key(|(_, rank)| *rank)
        .map(|(port, _)| port)
}

/// Admit from a snapshot only if the request is still waiting. `false` means another decision won the race.
pub fn write_admit(dir: &Path, id: &str, admit: &Admit) -> std::io::Result<bool> {
    lock_admission(dir)?.admit(id, admit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    Waiting,
    Admitted,
    Cancelled,
    Gone,
}

/// Arbitrate queue-off fallback at the same boundary as normal admission. No runner using this protocol starts
/// without an admit on disk. A request still on the enabled queue must wait for the next pass as usual.
pub fn claim_dispatch(dir: &Path, id: &str, now: f64) -> std::io::Result<Dispatch> {
    let _guard = lock_admission(dir)?;
    let Some(request) = read_request(dir, id).filter(|r| r.claim_dispatch && !r.service) else {
        return Ok(Dispatch::Gone);
    };
    if is_finished(dir, id) {
        return Ok(Dispatch::Cancelled);
    }
    if is_admitted(dir, id) {
        return Ok(Dispatch::Admitted);
    }
    if queueing(dir, now) {
        return Ok(Dispatch::Waiting);
    }
    let priced = load_of(&request.command, &[]);
    write_json(
        dir,
        &format!("{id}.admit"),
        &Admit {
            at: now,
            by: priced.by,
            load: priced.load,
        },
    )?;
    Ok(Dispatch::Admitted)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedRemoval {
    Removed,
    Started,
    Unsupported,
    Gone,
}

/// Cancel only a not-yet-admitted runner which promised to obtain a dispatch permit.
pub fn remove_queued(dir: &Path, id: &str) -> std::io::Result<QueuedRemoval> {
    let _guard = lock_admission(dir)?;
    let Some(request) = read_request(dir, id) else {
        return Ok(QueuedRemoval::Gone);
    };
    if is_admitted(dir, id) || request.service {
        return Ok(QueuedRemoval::Started);
    }
    if !request.claim_dispatch {
        return Ok(QueuedRemoval::Unsupported);
    }
    if is_finished(dir, id) {
        return Ok(QueuedRemoval::Gone);
    }
    write_cancel(dir, id)?;
    Ok(QueuedRemoval::Removed)
}

fn is_finished(dir: &Path, id: &str) -> bool {
    is_cancelled(dir, id) || dir.join(format!("{id}.done")).exists()
}

/// The panel's cancel; a failed write is the caller's to report.
pub fn write_cancel(dir: &Path, id: &str) -> std::io::Result<()> {
    write_atomic(dir, &format!("{id}.cancel"), b"")
}

/// Stop tracking `id`: the pool stops charging it, the process keeps running. A failed write is the caller's to report.
pub fn write_untrack(dir: &Path, id: &str, untrack: &Untrack) -> std::io::Result<()> {
    write_json(dir, &format!("{id}.untrack"), untrack)
}

pub fn write_done(dir: &Path, id: &str, code: i32) {
    let _ = write_json(
        dir,
        &format!("{id}.done"),
        &serde_json::json!({ "code": code }),
    );
}

pub fn is_admitted(dir: &Path, id: &str) -> bool {
    dir.join(format!("{id}.admit")).exists()
}

pub fn is_cancelled(dir: &Path, id: &str) -> bool {
    dir.join(format!("{id}.cancel")).exists()
}

/// The runner's newest output report (`<id>.output`): when the command's output last grew, epoch ms on overlordd's clock
/// (the file is written only when it did), and its last lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output {
    #[serde(rename = "at")]
    pub at_ms: f64,
    pub tail: Vec<String>,
}

impl Output {
    /// When the output last grew, in epoch seconds (the supervisor's clock).
    pub fn at_s(&self) -> f64 {
        ms_to_s(self.at_ms)
    }
}

/// Epoch milliseconds (the process files' clock) as epoch seconds (the supervisor's).
pub fn ms_to_s(ms: f64) -> f64 {
    ms / 1000.0
}

/// Epoch seconds as epoch milliseconds: [`ms_to_s`] the other way.
pub fn s_to_ms(s: f64) -> f64 {
    s * 1000.0
}

impl Request {
    /// When it was asked, in epoch seconds.
    pub fn at_s(&self) -> f64 {
        ms_to_s(self.at)
    }
}

impl Admit {
    /// When it admitted, in epoch seconds.
    pub fn at_s(&self) -> f64 {
        ms_to_s(self.at)
    }
}

/// Lines of output a report carries: what a stalled run's notice quotes.
pub const OUTPUT_LINES: usize = 20;

pub fn write_output(dir: &Path, id: &str, output: &Output) -> std::io::Result<()> {
    write_json(dir, &format!("{id}.output"), output)
}

pub fn read_output(dir: &Path, id: &str) -> Option<Output> {
    parsed(&dir.join(format!("{id}.output")))
}

/// The supervisor's last CPU reading of a request's process tree (`<id>.sample`), epoch seconds: the tree's total CPU
/// time then, and when it last used more than an idle share of a core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub cpu_ms: f64,
    #[serde(rename = "at")]
    pub at_s: f64,
    #[serde(rename = "busy_at")]
    pub busy_at_s: f64,
}

pub fn write_sample(dir: &Path, id: &str, sample: &Sample) -> std::io::Result<()> {
    write_json(dir, &format!("{id}.sample"), sample)
}

pub fn read_sample(dir: &Path, id: &str) -> Option<Sample> {
    parsed(&dir.join(format!("{id}.sample")))
}

/// Confirm removal of the request and its side files. Absence is an idempotent success.
pub(super) fn remove_request(dir: &Path, id: &str) -> std::io::Result<()> {
    lock_admission(dir)?.remove(id)
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn remove_file(dir: &Path, name: &str) {
    let _ = fs::remove_file(dir.join(name));
}

/// The pass's mark; a failed write is the caller's to report.
pub fn write_heartbeat(dir: &Path, heartbeat: &Heartbeat) -> std::io::Result<()> {
    write_json(dir, "daemon.json", heartbeat)
}

pub fn read_heartbeat(dir: &Path) -> Option<Heartbeat> {
    parsed(&dir.join("daemon.json"))
}

/// Whether runners should queue: an overlordd wrote the heartbeat lately, with the queue on.
pub fn queueing(dir: &Path, now_ms: f64) -> bool {
    let Some(heartbeat) = read_heartbeat(dir) else {
        return false;
    };
    heartbeat.enabled && (now_ms - heartbeat.at_ms) < FRESH_MS
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use tempfile::TempDir;

    use super::*;

    fn request() -> Request {
        Request {
            session: Some("Ann".to_owned()),
            at: 1000.0,
            command: "bun test ./test".to_owned(),
            cwd: "/repo".to_owned(),
            pid: 42,
            port: None,
            service: false,
            ticket: None,
            workspace: "/test/x".to_owned(),
            on_move: None,
            claim_dispatch: false,
        }
    }

    #[test]
    fn a_request_that_cannot_be_removed_does_not_lose_its_permit() {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("a.request.json")).unwrap();
        fs::write(dir.path().join("a.admit"), b"permit").unwrap();

        assert!(remove_request(dir.path(), "a").is_err());
        assert_eq!(fs::read(dir.path().join("a.admit")).unwrap(), b"permit");

        fs::remove_dir(dir.path().join("a.request.json")).unwrap();
        remove_request(dir.path(), "a").unwrap();
        remove_request(dir.path(), "a").unwrap();
        assert!(!dir.path().join("a.admit").exists());
    }

    #[test]
    fn a_request_its_admit_cancel_and_done_read_back() {
        let dir = TempDir::new().unwrap();
        write_request(dir.path(), "a.r1", &request()).unwrap();
        assert_eq!(
            list_requests(dir.path()).requests,
            [Listed {
                id: "a.r1".to_owned(),
                request: request(),
                admit: None,
                cancelled: false,
                done: false,
                untracked: None,
            }]
        );
        let admit = Admit {
            at: 2000.0,
            by: None,
            load: Load::Heavy,
        };
        write_admit(dir.path(), "a.r1", &admit).unwrap();
        write_cancel(dir.path(), "a.r1").unwrap();
        write_done(dir.path(), "a.r1", 0);
        assert_eq!(
            list_requests(dir.path()).requests[0],
            Listed {
                id: "a.r1".to_owned(),
                request: request(),
                admit: Some(admit),
                cancelled: true,
                done: true,
                untracked: None,
            }
        );
        remove_request(dir.path(), "a.r1").unwrap();
        assert_eq!(list_requests(dir.path()), ListedDir::default());
    }

    #[test]
    fn queued_removal_prevents_admission_and_fallback_dispatch() {
        let dir = TempDir::new().unwrap();
        let id = "a.waiting";
        let opted_in = Request {
            claim_dispatch: true,
            ..request()
        };
        write_request(dir.path(), id, &opted_in).unwrap();
        assert_eq!(
            remove_queued(dir.path(), id).unwrap(),
            QueuedRemoval::Removed
        );
        assert!(is_cancelled(dir.path(), id));
        assert!(
            !write_admit(
                dir.path(),
                id,
                &Admit {
                    at: 1200.0,
                    by: None,
                    load: Load::Heavy,
                }
            )
            .unwrap()
        );
        assert_eq!(
            claim_dispatch(dir.path(), id, 1200.0).unwrap(),
            Dispatch::Cancelled
        );
        assert!(!is_admitted(dir.path(), id));
    }

    #[test]
    fn queue_off_dispatch_cannot_be_cancelled_by_queued_only_removal() {
        let dir = TempDir::new().unwrap();
        let id = "a.waiting";
        write_request(
            dir.path(),
            id,
            &Request {
                claim_dispatch: true,
                ..request()
            },
        )
        .unwrap();
        write_heartbeat(
            dir.path(),
            &Heartbeat {
                at_ms: 1000.0,
                enabled: true,
                sessions: 1.0,
                host: crate::processes::measure::HostLoad::Unsampled,
            },
        )
        .unwrap();
        assert_eq!(
            claim_dispatch(dir.path(), id, 1200.0).unwrap(),
            Dispatch::Waiting
        );
        assert_eq!(
            claim_dispatch(dir.path(), id, 1000.0 + FRESH_MS + 1.0).unwrap(),
            Dispatch::Admitted
        );
        assert_eq!(
            remove_queued(dir.path(), id).unwrap(),
            QueuedRemoval::Started
        );
        assert!(!is_cancelled(dir.path(), id));
        assert!(is_admitted(dir.path(), id));
    }

    #[test]
    fn legacy_queue_entry_is_never_cancelled_by_queued_only_removal() {
        let dir = TempDir::new().unwrap();
        let id = "a.legacy";
        write_request(dir.path(), id, &request()).unwrap();
        assert_eq!(
            remove_queued(dir.path(), id).unwrap(),
            QueuedRemoval::Unsupported
        );
        assert!(!is_cancelled(dir.path(), id));
    }

    #[test]
    fn a_command_is_bounded_in_utf16_units_so_the_runner_and_the_pass_agree() {
        let dir = TempDir::new().unwrap();
        let fits = Request {
            command: "é".repeat(MAX_COMMAND),
            ..request()
        };
        write_request(dir.path(), "a.r1", &fits).unwrap();
        let past = Request {
            command: "é".repeat(MAX_COMMAND + 1),
            ..request()
        };
        write_request(dir.path(), "a.r2", &past).unwrap();
        let listed: Vec<String> = list_requests(dir.path())
            .requests
            .into_iter()
            .map(|l| l.id)
            .collect();
        assert_eq!(listed, ["a.r1"]);
        assert!(!command_too_long(&fits.command));
        assert!(command_too_long(&past.command));
    }

    #[test]
    fn a_temp_file_a_bad_id_and_garbage_are_never_listed() {
        let dir = TempDir::new().unwrap();
        let body = serde_json::to_string(&request()).unwrap();
        fs::write(dir.path().join(".a.r1.request.json.1.tmp"), &body).unwrap();
        fs::write(dir.path().join("bad id.request.json"), &body).unwrap();
        fs::write(dir.path().join("b.r1.request.json"), "{not json").unwrap();
        fs::write(dir.path().join("c.r1.request.json"), r#"{"command":"x"}"#).unwrap();
        assert_eq!(list_requests(dir.path()).requests, []);
    }

    #[test]
    fn output_and_sample_keep_their_file_names_and_units() {
        let output = Output {
            at_ms: 1500.0,
            tail: vec!["x".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(&output).unwrap(),
            serde_json::json!({ "at": 1500.0, "tail": ["x"] })
        );
        assert!((output.at_s() - 1.5).abs() < f64::EPSILON);
        let sample = Sample {
            cpu_ms: 7.0,
            at_s: 2.0,
            busy_at_s: 1.0,
        };
        assert_eq!(
            serde_json::to_value(&sample).unwrap(),
            serde_json::json!({ "cpu_ms": 7.0, "at": 2.0, "busy_at": 1.0 })
        );
        let dir = TempDir::new().unwrap();
        write_sample(dir.path(), "s.r1", &sample).unwrap();
        assert_eq!(read_sample(dir.path(), "s.r1"), Some(sample));
    }
}
