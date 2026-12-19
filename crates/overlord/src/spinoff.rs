//! A spin-off: a disposable fork of a session's transcript the user chats with beside the session, one live per web
//! session owner. It forks through omp's own `--fork`, runs as an ephemeral child of the session host
//! ([`crate::rpc::supervisor`]) under the name `spinoff-<id>`, reads and searches the repository (`read,grep,glob`) and
//! changes nothing; what it answers never reaches the session it forked.
//!
//! It ends when its owner closes it, when no ping reached it for [`SILENCE`], when its owner opens another, and when
//! overlordd stops; overlordd's boot wipes what a crash left ([`Spinoffs::wipe`]). Each lives in `<state>/spinoffs/<id>`
//! (its overlay, its prompt, its own session files), removed with it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use overlord_core::Error;
use overlord_core::clock::Clock;
use overlord_node_proto::session::{Fork, SpawnSpec};
use serde_json::Value;

use crate::atomic_file;
use crate::locks::lock;
use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::backend::Backend;

/// How long a spin-off lives without a ping from its owner's browser (which pings every 30 s while it is open).
pub const SILENCE: Duration = Duration::from_secs(90);
/// How often the sweeper looks for a silent one.
const SWEEP: Duration = Duration::from_secs(15);
/// The session name of the spin-off `id` in the session host.
const SESSION_PREFIX: &str = "spinoff-";

/// The system prompt a spin-off appends to its parent's.
const PROMPT: &str = "# Spin-off\n\nYou are a disposable fork of the session above, opened so the user can ask a side question without \
disturbing it. You may read and search the repository. You cannot change anything, run anything or reach any other \
session or service, and your answers never reach the session you were forked from: say so if the user asks you to \
act on it, and answer from what you can read.\n";

/// The omp overlay of a spin-off, after omp's own: no MCP server (none is named `spinoff-none`) and no subagents on
/// other instances.
const OVERLAY: &str = "mcp:\n  allowedServers: [\"spinoff-none\"]\ntask:\n  crossInstance: false\n";

/// The identity a spin-off's guard reads: a documentalist (no merge verbs), not the main session, and nothing that names a session to
/// overlordd or opens its API (`OVERLORD_SESSION`, `OVERLORD_KEY`, `OVERLORD_TOKEN`, `OVERLORD_URL`): the guard then
/// treats it as a session barred from the host's secret files, and it cannot call overlordd.
pub fn spinoff_env() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("OVERLORD_PROFILE".to_owned(), "documentalist".to_owned()),
        ("OVERLORD_MAIN".to_owned(), "0".to_owned()),
    ])
}

/// One live spin-off.
#[derive(Debug)]
struct Live {
    id: String,
    last_ping: Duration,
}

/// The live spin-offs, by owner (the web session's subject).
#[derive(Debug)]
pub struct Spinoffs {
    backend: Arc<dyn Backend>,
    clock: Arc<dyn Clock>,
    root: PathBuf,
    silence: Duration,
    live: Mutex<BTreeMap<String, Live>>,
    /// Held across an open, so two opens of one owner never both survive.
    opening: tokio::sync::Mutex<()>,
    sweeping: AtomicBool,
}

fn session_name(id: &str) -> String {
    format!("{SESSION_PREFIX}{id}")
}

impl Spinoffs {
    /// Spin-offs of `backend`'s sessions, kept under `root` (`<state>/spinoffs`), ended after [`SILENCE`].
    pub fn new(backend: Arc<dyn Backend>, clock: Arc<dyn Clock>, root: PathBuf) -> Spinoffs {
        Spinoffs {
            backend,
            clock,
            root,
            silence: SILENCE,
            live: Mutex::new(BTreeMap::new()),
            opening: tokio::sync::Mutex::new(()),
            sweeping: AtomicBool::new(false),
        }
    }

    /// The same with `silence` as the time without a ping that ends one.
    #[must_use]
    pub fn with_silence(mut self, silence: Duration) -> Spinoffs {
        self.silence = silence;
        self
    }

    /// Empty the root: what a previous overlordd left is not resumed, it is removed. Before any open.
    pub fn wipe(&self) -> Result<(), Error> {
        match std::fs::remove_dir_all(&self.root) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&self.root, &e)),
        }
        create_private_dir(&self.root)
    }

    /// Fork `parent` for `owner`, ending the spin-off `owner` already had: its id.
    pub async fn open(self: &Arc<Self>, owner: &str, parent: &str) -> Result<String, Error> {
        let _opening = self.opening.lock().await;
        if self.backend.node_of(parent).is_some() {
            return Err(Error::refused(format!(
                "{parent} runs on a node: a spin-off forks sessions of this host only"
            )));
        }
        let status = self
            .backend
            .status(parent)
            .await?
            .status
            .filter(|s| s.running)
            .ok_or_else(|| Error::refused(format!("{parent} is not running")))?;
        let source = status
            .session
            .filter(|file| Path::new(file).is_file())
            .ok_or_else(|| {
                Error::refused(format!(
                    "{parent} has no session file yet: send it a message first"
                ))
            })?;
        let cwd = status
            .cwd
            .ok_or_else(|| Error::refused(format!("{parent} has no working directory")))?;
        let model = self.model_of(parent).await?;
        let previous = lock(&self.live).remove(owner);
        if let Some(previous) = previous {
            self.end(previous).await;
        }

        let id = crate::digest::hex(&crate::digest::random_bytes(8)?);
        let dir = self.root.join(&id);
        let spec = prepare(&dir, &id, source, cwd, model)?;
        if let Err(e) = self.backend.start(&spec).await {
            remove_dir(&dir);
            return Err(e);
        }
        lock(&self.live).insert(
            owner.to_owned(),
            Live {
                id: id.clone(),
                last_ping: self.clock.monotonic(),
            },
        );
        self.ensure_sweeper();
        Ok(id)
    }

    /// The model the parent runs now, `provider/id[:thinking]`, as `set-model` records it; `None` when the agent names
    /// none.
    async fn model_of(&self, parent: &str) -> Result<Option<String>, Error> {
        let state = self
            .backend
            .command(parent, &AgentCommand::GetState)
            .await?;
        let text = |value: Option<&Value>, key: &str| {
            value
                .and_then(|v| v.get(key))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
        };
        let model = state.get("model");
        let Some((provider, id)) = text(model, "provider").zip(text(model, "id")) else {
            return Ok(None);
        };
        let level = state
            .get("thinkingLevel")
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty());
        Ok(Some(match level {
            Some(level) => format!("{provider}/{id}:{level}"),
            None => format!("{provider}/{id}"),
        }))
    }

    /// The session host's name of `owner`'s spin-off `id`; not found when `owner` has none by that id.
    pub fn session_of(&self, owner: &str, id: &str) -> Result<String, Error> {
        match lock(&self.live).get(owner) {
            Some(live) if live.id == id => Ok(session_name(id)),
            _ => Err(Error::NotFound(format!("no spin-off {id}"))),
        }
    }

    pub async fn prompt(&self, owner: &str, id: &str, message: &str) -> Result<(), Error> {
        let session = self.session_of(owner, id)?;
        self.touch(owner);
        self.backend.prompt(&session, message, None, &[]).await
    }

    pub async fn abort(&self, owner: &str, id: &str) -> Result<(), Error> {
        let session = self.session_of(owner, id)?;
        self.backend.abort(&session).await
    }

    /// The owner's browser is still there.
    pub fn ping(&self, owner: &str, id: &str) -> Result<(), Error> {
        self.session_of(owner, id)?;
        self.touch(owner);
        Ok(())
    }

    fn touch(&self, owner: &str) {
        let now = self.clock.monotonic();
        if let Some(live) = lock(&self.live).get_mut(owner) {
            live.last_ping = now;
        }
    }

    /// End `owner`'s spin-off `id` for good. Closing one already gone is not an error; closing another owner's is.
    pub async fn close(&self, owner: &str, id: &str) -> Result<(), Error> {
        let mine = {
            let mut live = lock(&self.live);
            if live.get(owner).is_some_and(|l| l.id == id) {
                live.remove(owner)
            } else if live.values().any(|l| l.id == id) {
                return Err(Error::NotFound(format!("no spin-off {id}")));
            } else {
                None
            }
        };
        if let Some(live) = mine {
            self.end(live).await;
        }
        Ok(())
    }

    /// End every spin-off no ping reached for the silence.
    pub async fn sweep(&self) {
        let now = self.clock.monotonic();
        let silent: Vec<Live> = {
            let mut live = lock(&self.live);
            let owners: Vec<String> = live
                .iter()
                .filter(|(_, l)| now.saturating_sub(l.last_ping) >= self.silence)
                .map(|(owner, _)| owner.clone())
                .collect();
            owners
                .iter()
                .filter_map(|owner| live.remove(owner))
                .collect()
        };
        for live in silent {
            tracing::info!(
                "spinoff {}: no ping for {}s, closed",
                live.id,
                self.silence.as_secs()
            );
            self.end(live).await;
        }
    }

    /// End every spin-off, as overlordd stops.
    pub async fn close_all(&self) {
        let all: Vec<Live> = std::mem::take(&mut *lock(&self.live))
            .into_values()
            .collect();
        for live in all {
            self.end(live).await;
        }
    }

    /// Stop the child and remove its directory; a child that outlives its stop is logged, the directory goes anyway.
    async fn end(&self, live: Live) {
        match self.backend.stop(&session_name(&live.id)).await {
            Ok(None) => {}
            Ok(Some(why)) => tracing::warn!("spinoff {}: {why}", live.id),
            Err(e) => tracing::warn!("spinoff {}: not stopped: {}", live.id, e.message()),
        }
        remove_dir(&self.root.join(&live.id));
    }

    /// The task that sweeps, started by the first open and gone with the last reference.
    fn ensure_sweeper(self: &Arc<Self>) {
        if self.sweeping.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak: Weak<Spinoffs> = Arc::downgrade(self);
        let clock = Arc::clone(&self.clock);
        tokio::spawn(async move {
            loop {
                clock.sleep(SWEEP).await;
                let Some(spinoffs) = weak.upgrade() else {
                    return;
                };
                spinoffs.sweep().await;
            }
        });
    }
}

fn create_private_dir(dir: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| Error::io(dir, &e))
}

fn remove_dir(dir: &Path) {
    if let Err(e) = std::fs::remove_dir_all(dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("spinoff: {} not removed: {e}", dir.display());
    }
}

/// The spin-off's directory with its overlay, its prompt and an empty directory for its own session files, and the
/// spec that starts it there.
fn prepare(
    dir: &Path,
    id: &str,
    source: String,
    cwd: String,
    model: Option<String>,
) -> Result<SpawnSpec, Error> {
    create_private_dir(dir)?;
    let session_dir = dir.join("sessions");
    create_private_dir(&session_dir)?;
    let overlay = dir.join("config.yml");
    let prompt = dir.join("prompt.md");
    for (path, text) in [(&overlay, OVERLAY), (&prompt, PROMPT)] {
        atomic_file::write(path, text.as_bytes(), Some(0o600)).map_err(|e| Error::io(path, &e))?;
    }
    let mut spec = SpawnSpec::blank(&session_name(id));
    spec.cwd = Some(cwd);
    spec.env = spinoff_env();
    spec.model = model;
    spec.append_system_prompt = vec![prompt.to_string_lossy().into_owned()];
    spec.config = vec![overlay.to_string_lossy().into_owned()];
    spec.fork = Some(Fork {
        source,
        session_dir: session_dir.to_string_lossy().into_owned(),
    });
    Ok(spec)
}
