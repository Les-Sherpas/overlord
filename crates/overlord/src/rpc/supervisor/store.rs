//! The supervisor's file side: the store (`session-host.json`: `readStore` and the write `persist` does), the orphan
//! check (`orphanAlive`, `ProcessReader`) and `exitedMidTurn`.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::LogFn;
use overlord_node_proto::session::SpawnSpec;

/// The store's format number (`"version"` in the file).
pub const STORE_VERSION: u32 = 3;

/// The format `read_store` still reads and upgrades: its main session's `OVERLORD_PROFILE` is `soul`, which is
/// `lead` from [`STORE_VERSION`] on.
const STORE_VERSION_SOUL: u32 = 2;

/// Bytes of a session's tail searched for that message: a small one, and the session's last message.
const TAIL_BYTES: u64 = 64 * 1024;

/// One kept entry: what to start the session on again, and the child that ran it last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredEntry {
    /// The home's label.
    pub label: String,
    /// The child that ran it last, when one ran: an orphan to reap if it outlived its host.
    pub pid: Option<u32>,
    /// The session it ran on: what a restart `--resume`s.
    pub session: Option<String>,
    /// What it was started (or homed) with.
    pub spec: SpawnSpec,
    /// Hibernated: its child was stopped idle, and its first use, not the boot, resumes it. Absent in a store an
    /// older release wrote: none was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hibernated: bool,
}

/// The file as written.
#[derive(Serialize)]
struct StoreOut<'a> {
    sessions: &'a BTreeMap<String, StoredEntry>,
    version: u32,
}

/// The file as read.
#[derive(Deserialize)]
struct StoreIn {
    sessions: BTreeMap<String, StoredEntry>,
    version: u32,
}

/// The kept entries, or none: a missing, corrupt or unknown file is a log line (a missing one is not even that),
/// never a crash loop.
pub fn read_store(path: &Path, log: &LogFn) -> BTreeMap<String, StoredEntry> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                log(&format!(
                    "rpc: {} not read, no session resumed: {e}",
                    path.display()
                ));
            }
            return BTreeMap::new();
        }
    };
    match serde_json::from_str::<StoreIn>(&text) {
        Ok(store) if store.version == STORE_VERSION => store.sessions,
        Ok(mut store) if store.version == STORE_VERSION_SOUL => {
            for entry in store.sessions.values_mut() {
                if let Some(profile) = entry.spec.env.get_mut("OVERLORD_PROFILE")
                    && profile == "soul"
                {
                    "lead".clone_into(profile);
                }
            }
            store.sessions
        }
        Ok(store) => {
            log(&format!(
                "rpc: {} ignored, no session resumed: version {} is not {STORE_VERSION}",
                path.display(),
                store.version
            ));
            BTreeMap::new()
        }
        Err(e) => {
            // A serde data error can quote the offending value. The file stores credentials.
            log(&format!(
                "rpc: {} ignored, no session resumed: invalid store ({:?} at line {}, column {})",
                path.display(),
                e.classify(),
                e.line(),
                e.column()
            ));
            BTreeMap::new()
        }
    }
}

/// Write every entry to `path`: compact JSON and a newline, through `<path>.tmp` (mode 0600) and a rename.
pub fn write_store(path: &Path, sessions: &BTreeMap<String, StoredEntry>) -> io::Result<()> {
    let mut text = serde_json::to_string(&StoreOut {
        sessions,
        version: STORE_VERSION,
    })?;
    text.push('\n');
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    fs::rename(&tmp, path)
}

/// How [`orphan_alive`] reads a process. Replaced in tests.
pub trait ProcessReader {
    /// `pid`'s argv; `None` for a pid that is gone (or unreadable).
    fn argv(&self, pid: u32) -> Option<Vec<String>>;
}

/// The machine's processes, read through `sysinfo`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemProcesses;

impl ProcessReader for SystemProcesses {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        let pid = Pid::from_u32(pid);
        let mut system = System::new().ok()?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::Always)
                .without_tasks(),
        );
        let argv = system.process(pid)?.cmd();
        Some(
            argv.iter()
                .map(|word| word.to_string_lossy().into_owned())
                .collect(),
        )
    }
}

/// True when `pid` still runs an rpc agent (`rpc-ui` one of its arguments): a child a killed overlordd, or the previous
/// release's session host, left behind; a pid that is gone is no orphan. Safe only in `load_stored`, before this host has spawned anything and while nobody
/// else hosts children: any `rpc-ui` process at that moment is an orphan. Called later, it could reap a live child.
pub fn orphan_alive(pid: u32, read: &dyn ProcessReader) -> bool {
    read.argv(pid)
        .is_some_and(|argv| argv.iter().any(|word| word == "rpc-ui"))
}

/// What omp appends on opening a session its previous process cut mid-turn (omp's own wording).
const OMP_ABORTED_TEXT: &str = "Previous OMP process exited before completing the turn.";
/// What Overlord's former native agent appended instead: a session it cut before the upgrade to omp still resumes.
/// Delete in a later release.
const NATIVE_ABORTED_TEXT: &str = "Previous agent process exited before completing the turn.";

/// True when the session's last message is the one the agent appends on opening a session whose previous process exited
/// mid-turn: a turn the restart cut that nothing has continued since. Unreadable reads as false.
pub fn exited_mid_turn(path: &Path) -> bool {
    let Ok((text, cut)) = tail(path) else {
        return false;
    };
    // A cut tail starts mid-line: that line is too long to be the marker anyway.
    let skip = usize::from(cut);
    let lines: Vec<&str> = text.split('\n').skip(skip).collect();
    for line in lines.iter().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let message = entry.get("message");
        let field = |key: &str| message.and_then(|m| m.get(key)).and_then(Value::as_str);
        return field("role") == Some("assistant")
            && field("stopReason") == Some("aborted")
            && matches!(field("errorMessage"), Some(t) if t == NATIVE_ABORTED_TEXT || t == OMP_ABORTED_TEXT);
    }
    false
}

/// The last `TAIL_BYTES` of the file, and whether that is less than all of it.
fn tail(path: &Path) -> io::Result<(String, bool)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let length = size.min(TAIL_BYTES);
    file.seek(SeekFrom::Start(size - length))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), size > length))
}

/// The orphan check, the store's file (new), and `exitedMidTurn`.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    /// A host whose every pid runs `argv`, or none.
    struct Host(Option<&'static [&'static str]>);

    impl ProcessReader for Host {
        fn argv(&self, _: u32) -> Option<Vec<String>> {
            self.0
                .map(|argv| argv.iter().map(|word| (*word).to_owned()).collect())
        }
    }

    #[test]
    fn an_orphan_has_rpc_ui_as_a_whole_argument_and_a_gone_pid_is_none() {
        let orphan = Host(Some(&["/opt/bin/agent", "--mode", "rpc-ui", "--no-ui"]));
        assert!(orphan_alive(7, &orphan));
        assert!(!orphan_alive(
            7,
            &Host(Some(&["agent", "--mode", "rpc-uix"]))
        ));
        assert!(!orphan_alive(
            7,
            &Host(Some(&["vim", "notes-on-rpc-ui.md"]))
        ));
        assert!(!orphan_alive(7, &Host(None)));
    }

    /// A `LogFn` and the lines it got.
    fn logs() -> (LogFn, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&lines);
        let log: LogFn = Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_owned()));
        (log, lines)
    }

    #[test]
    fn the_store_round_trips_compact_sorted_and_private() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("session-host.json");
        let mut spec = SpawnSpec::blank("Bob");
        spec.cwd = Some("/w".to_owned());
        spec.model = Some("prov/base:high".to_owned());
        spec.thinking = Some("auto".to_owned());
        spec.model_exact = true;
        let synthetic = "invented-launch-value-for-restore-test";
        spec.env
            .insert("OVERLORD_TOKEN".to_owned(), synthetic.to_owned());
        assert!(!format!("{spec:?}").contains(synthetic));
        let mut sessions = BTreeMap::new();
        sessions.insert(
            "Bob".to_owned(),
            StoredEntry {
                label: "b".to_owned(),
                pid: Some(12),
                session: Some("/s.jsonl".to_owned()),
                spec,
                hibernated: false,
            },
        );
        sessions.insert(
            "Al".to_owned(),
            StoredEntry {
                label: "a".to_owned(),
                pid: None,
                session: None,
                spec: SpawnSpec::blank("Al"),
                hibernated: false,
            },
        );
        write_store(&path, &sessions).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with("}\n") && !text.trim_end().contains('\n'),
            "{text}"
        );
        assert!(text.find("\"Al\"").unwrap() < text.find("\"Bob\"").unwrap());
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], json!(3));
        assert_eq!(value["sessions"]["Bob"]["spec"]["cwd"], json!("/w"));
        assert_eq!(value["sessions"]["Bob"]["spec"]["model_exact"], json!(true));
        assert!(value["sessions"]["Al"]["spec"].get("model_exact").is_none());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!dir.path().join("session-host.json.tmp").exists());
        let (log, lines) = logs();
        assert_eq!(read_store(&path, &log), sessions);
        assert!(lines.lock().unwrap().is_empty());
    }

    #[test]
    fn a_corrupt_or_unknown_store_reads_empty_with_a_log_line_and_a_missing_one_silently() {
        let dir = tempfile::TempDir::new().unwrap();
        let (log, lines) = logs();
        let missing = dir.path().join("missing.json");
        assert!(read_store(&missing, &log).is_empty());
        assert!(lines.lock().unwrap().is_empty());
        let corrupt = dir.path().join("corrupt.json");
        let synthetic = "invented-sensitive-store-value";
        fs::write(
            &corrupt,
            json!({"sessions": {}, "version": synthetic}).to_string(),
        )
        .unwrap();
        assert!(read_store(&corrupt, &log).is_empty());
        let newer = dir.path().join("newer.json");
        fs::write(&newer, r#"{"sessions":{},"version":4}"#).unwrap();
        assert!(read_store(&newer, &log).is_empty());
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with(&format!(
            "rpc: {} ignored, no session resumed: invalid store (Data at line 1, column ",
            corrupt.display()
        )));
        assert!(!lines[0].contains(synthetic));
        assert_eq!(
            lines[1],
            format!(
                "rpc: {} ignored, no session resumed: version 4 is not 3",
                newer.display()
            )
        );
    }

    #[test]
    fn finds_the_exited_mid_turn_message_after_a_message_longer_than_the_tail_it_reads() {
        let dir = tempfile::TempDir::new().unwrap();
        let session = dir.path().join("session.jsonl");
        let exited = |text: &str| {
            json!({
                "message": {
                    "content": [],
                    "errorMessage": text,
                    "role": "assistant",
                    "stopReason": "aborted",
                },
                "type": "message",
            })
        };
        let big = json!({
            "message": { "content": [{ "text": "x".repeat(200_000), "type": "text" }], "role": "user" },
            "type": "message",
        });
        let text = NATIVE_ABORTED_TEXT;
        fs::write(&session, format!("{big}\n{}\n", exited(text))).unwrap();
        assert!(exited_mid_turn(&session));
        fs::write(&session, format!("{}\n{big}\n", exited(text))).unwrap();
        assert!(!exited_mid_turn(&session));
        fs::write(&session, format!("{big}\n{}\n", exited(OMP_ABORTED_TEXT))).unwrap();
        assert!(exited_mid_turn(&session));
        fs::write(
            &session,
            format!("{big}\n{}\n", exited("Request was aborted")),
        )
        .unwrap();
        assert!(!exited_mid_turn(&session));
        assert!(!exited_mid_turn(&dir.path().join("missing.jsonl")));
    }
}
