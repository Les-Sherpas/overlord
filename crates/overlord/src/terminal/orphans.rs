//! Shells that outlived their overlordd. A shell is recorded (pid and process start time) in the ledger directory when
//! it opens and forgotten when it ends; a shell still recorded at the next start was left by a run that was killed or
//! crashed, since only an orderly stop closes every shell. [`Ledger::reap`] ends the ones whose process is still the
//! recorded one: a pid is never signalled on its number alone, as the system recycles pids.

use std::path::PathBuf;
use std::sync::Arc;

use overlord_core::exec::{Call, Exec};
use rustix::process::{Pid, Signal, kill_process_group};

/// What the ledger asks of the host's processes.
pub trait Processes: Send + Sync + std::fmt::Debug {
    /// When `pid` started, as a stable text, or `None` when no such process runs.
    fn started(&self, pid: u32) -> Option<String>;
    /// SIGKILL to the process group led by `pid` (a shell is the leader of its own session).
    fn kill_group(&self, pid: u32);
}

/// The host's processes, read with `ps`.
#[derive(Debug)]
pub struct HostProcesses {
    exec: Arc<dyn Exec>,
}

impl HostProcesses {
    pub fn new(exec: Arc<dyn Exec>) -> HostProcesses {
        HostProcesses { exec }
    }
}

impl Processes for HostProcesses {
    fn started(&self, pid: u32) -> Option<String> {
        let ran = self
            .exec
            .run(&Call::new(["ps", "-o", "lstart=", "-p", &pid.to_string()]));
        let start = ran.out.trim();
        (ran.code == 0 && !start.is_empty()).then(|| start.to_owned())
    }

    fn kill_group(&self, pid: u32) {
        if let Some(group) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

/// A shell this ledger ended at start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaped {
    pub id: String,
    pub pid: u32,
}

/// One file per open shell in `dir`, named by the terminal's id: `<pid>\n<start time>`.
#[derive(Debug)]
pub struct Ledger {
    dir: PathBuf,
    processes: Arc<dyn Processes>,
}

impl Ledger {
    pub fn new(dir: PathBuf, processes: Arc<dyn Processes>) -> Ledger {
        Ledger { dir, processes }
    }

    /// Records terminal `id`'s shell `pid`; a shell that cannot be recorded still runs, but a crash would orphan it.
    pub fn record(&self, id: &str, pid: u32) {
        let Some(start) = self.processes.started(pid) else {
            tracing::warn!("terminals: {id}: shell {pid} has no start time: not recorded");
            return;
        };
        let written = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(self.dir.join(id), format!("{pid}\n{start}")));
        if let Err(e) = written {
            tracing::warn!("terminals: {id}: shell {pid} not recorded: {e}");
        }
    }

    pub fn forget(&self, id: &str) {
        let _ = std::fs::remove_file(self.dir.join(id));
    }

    /// Ends every recorded shell whose process still started when it was recorded, and empties the ledger.
    pub fn reap(&self) -> Vec<Reaped> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut reaped = Vec::new();
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            let recorded = std::fs::read_to_string(entry.path()).ok();
            let _ = std::fs::remove_file(entry.path());
            let Some((pid, start)) = recorded.as_deref().and_then(|text| {
                let (pid, start) = text.split_once('\n')?;
                Some((pid.parse::<u32>().ok()?, start))
            }) else {
                tracing::warn!("terminals: {id}: unreadable ledger entry dropped");
                continue;
            };
            if self.processes.started(pid).as_deref() == Some(start) {
                self.processes.kill_group(pid);
                tracing::info!("terminals: {id}: shell {pid} left by a previous run ended");
                reaped.push(Reaped { id, pid });
            }
        }
        reaped
    }
}
