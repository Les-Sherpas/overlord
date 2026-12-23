//! The supervisor's hibernation (see the module's doc in `mod.rs`): the idle sweep that stops a child idle past
//! [`SupervisorOptions::hibernate_after`](super::SupervisorOptions::hibernate_after) and trims its build output, and
//! the wake that resumes it on its session file before anything addressed to it is delivered.
//!
//! A trim stays inside the directories that are the session's alone ([`own_homes`]): its private temp directory, and
//! its cwd and home when no other session's cwd or home is, lies in or holds one of them, when neither lies in a
//! repository's own checkout ([`trim::home_allowed`]), and never the main session's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::Error;
use overlord_core::physical_path::physical_path;
use serde_json::{Value, json};

use super::{
    COMMAND_TIMEOUT, Entry, IDLE_SWEEP, KILL_TIMEOUT, Mode, Nap, RestartFailure, STOP_TIMEOUT,
    State, Supervisor, Wake, spawn, tmpdir,
};
use crate::trim::{self, Descend, Trimmed};

impl Supervisor {
    /// The session's entry id once anything addressed to it may be delivered: a hibernated session is resumed first
    /// ([`Supervisor::awake`]); refused, as before, when its child is not ready.
    pub(super) async fn ready_awake(&self, session: &str, what: &str) -> Result<u64, Error> {
        self.awake(session, what).await?;
        self.ready(session)
    }

    /// Something is addressed to `session` now: its idle time starts again, a hibernation still asking its agent is
    /// cancelled, and a hibernated session is resumed on its session file (the boot's `--resume`), its handshake
    /// awaited. Concurrent uses start one child: the first resumes it, the others wait for that start, as they wait for
    /// a hibernation in progress to end. A session the supervisor does not hold is left to the caller's own refusal.
    pub(super) async fn awake(&self, session: &str, what: &str) -> Result<(), Error> {
        loop {
            let mut changes = self.0.changes.subscribe();
            let step = {
                let mut state = self.lock();
                let now = self.0.opts.clock.now();
                match state.entries.get_mut(session) {
                    None => Wake::Ready,
                    Some(Entry {
                        gave_up: Some(RestartFailure::SavedChoice(reason)),
                        ..
                    }) => Wake::Refuse(reason.clone()),
                    Some(entry) => match entry.nap {
                        Nap::Awake | Nap::Checking => {
                            entry.nap = Nap::Awake;
                            entry.idle_since = now;
                            Wake::Ready
                        }
                        // Stopping with no child left only trims: the stop is done, the wake waits for the trim.
                        Nap::Stopping | Nap::Waking => Wake::Wait,
                        Nap::Asleep => {
                            entry.nap = Nap::Waking;
                            Wake::Start(entry.id)
                        }
                    },
                }
            };
            match step {
                Wake::Ready => return Ok(()),
                // Every step that ends a wait (the exit, the trim, a wake's end) is a change.
                Wake::Wait => {
                    let _ = changes.changed().await;
                }
                Wake::Start(id) => {
                    let sup = self.clone();
                    let session = session.to_owned();
                    let what = what.to_owned();
                    // A client disconnect cannot strand this entry in Waking.
                    return tokio::spawn(async move { sup.wake(&session, id, &what).await })
                        .await
                        .map_err(Error::internal)?;
                }
                Wake::Refuse(reason) => {
                    return Err(Error::refused(format!("rpc {session}: {reason}")));
                }
            }
        }
    }

    /// Resume the hibernated entry and mark it awake. A failed launch leaves it hibernated; an unavailable saved
    /// choice also leaves a refusal for later uses, until an explicit start or another boot.
    async fn wake(&self, session: &str, id: u64, what: &str) -> Result<(), Error> {
        let started = self.spawn_child(session, Mode::Wake(id)).await;
        let woke = {
            let mut state = self.lock();
            let now = self.0.opts.clock.now();
            if let Some(entry) = state
                .entries
                .get_mut(session)
                .filter(|e| e.id == id && e.nap == Nap::Waking)
            {
                let has_child = entry.child.is_some();
                if has_child {
                    entry.nap = Nap::Awake;
                    entry.idle_since = now;
                } else {
                    entry.nap = Nap::Asleep;
                }
                self.persist(&state);
                has_child
            } else {
                false
            }
        };
        self.changed();
        match started {
            Ok(()) => {
                if woke {
                    self.log(&format!("rpc: {session} woke for {what}"));
                }
                Ok(())
            }
            Err(e) => {
                self.log(&format!("rpc: {session} not woken for {what}: {e}"));
                Err(e)
            }
        }
    }

    /// Every [`IDLE_SWEEP`], hibernate the idle children on a task of its own, so this tick's restarts do not wait for
    /// it; one sweep at a time.
    pub(super) fn sweep_idle(&self, now: f64) {
        if self.0.opts.hibernate_after.is_none() {
            return;
        }
        {
            let mut state = self.lock();
            if state.closing || state.sweeping || now < state.idle_due_at {
                return;
            }
            state.idle_due_at = now + IDLE_SWEEP.as_secs_f64();
            state.sweeping = true;
        }
        let sup = self.clone();
        spawn(async move {
            // Cleared on every way out of the task, a panic included, or no sweep would ever run again.
            struct Sweeping(Supervisor);
            impl Drop for Sweeping {
                fn drop(&mut self) {
                    self.0.lock().sweeping = false;
                }
            }
            let guard = Sweeping(sup);
            guard.0.hibernate_idle().await;
        });
    }

    /// Hibernate every child idle ([`Entry::idle`]) for the grace or more, all at once: each agent is asked whether a
    /// turn runs (a turn a peer started over IRC shows nowhere else), and a settled one is stopped, its entry kept and
    /// marked, its build output trimmed. Returns the sessions it hibernated, sorted.
    pub async fn hibernate_idle(&self) -> Vec<String> {
        let Some(grace) = self.0.opts.hibernate_after else {
            return Vec::new();
        };
        let now = self.0.opts.clock.now();
        let due: Vec<(String, u64, f64)> = {
            let mut state = self.lock();
            if state.closing {
                return Vec::new();
            }
            state
                .entries
                .iter_mut()
                .filter(|(_, e)| {
                    e.nap == Nap::Awake && e.idle() && now - e.idle_since >= grace.as_secs_f64()
                })
                .map(|(session, e)| {
                    e.nap = Nap::Checking;
                    (session.clone(), e.id, now - e.idle_since)
                })
                .collect()
        };
        let mut naps = tokio::task::JoinSet::new();
        for (session, entry_id, idle) in due {
            let sup = self.clone();
            naps.spawn(async move {
                sup.hibernate(&session, entry_id, idle)
                    .await
                    .then_some(session)
            });
        }
        let mut slept = Vec::new();
        while let Some(done) = naps.join_next().await {
            if let Ok(Some(session)) = done {
                slept.push(session);
            }
        }
        slept.sort();
        slept
    }

    /// Hibernate one chosen session (its entry `entry_id` marked [`Nap::Checking`]) idle `idle` seconds: true once
    /// its child is stopped and its entry marked hibernated. Anything addressed to it meanwhile, a turn its agent
    /// reports, or anything else that makes it busy, keeps it awake.
    async fn hibernate(&self, session: &str, entry_id: u64, idle: f64) -> bool {
        let asked = self
            .request(
                session,
                Some(entry_id),
                json!({ "type": "get_state" }),
                COMMAND_TIMEOUT,
            )
            .await;
        let settled = asked.as_ref().is_ok_and(|data| {
            data.get("isSettled").and_then(Value::as_bool) == Some(true)
                && data.get("isStreaming").and_then(Value::as_bool) != Some(true)
        });
        if let Ok(data) = &asked {
            self.record_session(session, entry_id, data, true);
        }
        let Some(child_id) = self.nap_child(session, entry_id, settled) else {
            return false;
        };
        if !self.stop_for_nap(session, entry_id, child_id).await {
            return false;
        }
        // The exit kept the entry ([`Nap::Stopping`]): the trim runs before any wake may start a child on it again.
        let Some(roots) = self.nap_roots(session, entry_id) else {
            // A stop since: the session ended, its own stop cleans up.
            return false;
        };
        let trimmed = trim_off_lock(roots).await;
        let hibernated = self.mark_asleep(session, entry_id);
        self.changed();
        if hibernated {
            self.log(&format!(
                "rpc: {session} hibernated after {} min idle",
                minutes(idle)
            ));
        }
        match trimmed {
            Ok(trimmed) if !trimmed.is_empty() => {
                self.log(&format!(
                    "rpc: {session} hibernated: trimmed {}",
                    trimmed.summary()
                ));
            }
            Ok(_) => {}
            Err(e) => self.log(&format!("rpc: {session} hibernated: not trimmed: {e}")),
        }
        hibernated
    }

    /// Under the lock: the child of the entry `entry_id` still [`Nap::Checking`] goes on to its stop (the entry marked
    /// [`Nap::Stopping`]) when its agent reads `settled` and the entry is idle; otherwise the entry is awake again, its
    /// idle time starting now. `None`: no stop.
    fn nap_child(&self, session: &str, entry_id: u64, settled: bool) -> Option<u64> {
        let mut state = self.lock();
        let now = self.0.opts.clock.now();
        let entry = state
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id && e.nap == Nap::Checking)?;
        let Some(child_id) = entry
            .child
            .as_ref()
            .map(|c| c.child_id)
            .filter(|_| settled && entry.idle())
        else {
            entry.nap = Nap::Awake;
            entry.idle_since = now;
            return None;
        };
        entry.nap = Nap::Stopping;
        Some(child_id)
    }

    /// Stop the napping child `child_id`: SIGTERM, then SIGKILL. False when it outlives both, its entry awake again. No
    /// child to stop: it exited on its own since the lock was released, and its exit kept the entry
    /// ([`Nap::Stopping`]); the hibernation goes on to the trim, or the entry would stay `Stopping` for good.
    async fn stop_for_nap(&self, session: &str, entry_id: u64, child_id: u64) -> bool {
        let Some(mut exited) = self.exit_of(session, entry_id, child_id) else {
            return true;
        };
        self.signal_child(session, child_id, rustix::process::Signal::TERM);
        if self.wait_exit(&mut exited, STOP_TIMEOUT).await {
            return true;
        }
        self.signal_child(session, child_id, rustix::process::Signal::KILL);
        if self.wait_exit(&mut exited, KILL_TIMEOUT).await {
            return true;
        }
        self.log(&format!(
            "rpc: {session} not hibernated: it did not exit within {}s after SIGTERM",
            STOP_TIMEOUT.as_secs()
        ));
        if let Some(entry) = self
            .lock()
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id && e.nap == Nap::Stopping)
        {
            entry.nap = Nap::Awake;
        }
        self.changed();
        false
    }

    /// The directories a hibernation of the entry `entry_id`, still [`Nap::Stopping`], trims: its temp directory and
    /// the homes that are its own alone. `None` once the entry is gone or no longer stopping.
    fn nap_roots(&self, session: &str, entry_id: u64) -> Option<Vec<(PathBuf, Descend)>> {
        let state = self.lock();
        let entry = state
            .entries
            .get(session)
            .filter(|e| e.id == entry_id && e.nap == Nap::Stopping)?;
        let mut roots = self.tmp_root_of(session);
        roots.extend(own_homes(
            &state,
            session,
            home_paths(&state, session, entry),
        ));
        Some(roots)
    }

    /// The entry `entry_id`, still [`Nap::Stopping`], marked hibernated, and the store rewritten either way: true
    /// when it was marked.
    fn mark_asleep(&self, session: &str, entry_id: u64) -> bool {
        let mut state = self.lock();
        let marked = match state
            .entries
            .get_mut(session)
            .filter(|e| e.id == entry_id && e.nap == Nap::Stopping)
        {
            Some(entry) => {
                entry.nap = Nap::Asleep;
                true
            }
            None => false,
        };
        self.persist(&state);
        marked
    }

    /// The exit watch of the session's child `child_id`, while the entry `entry_id` still runs it.
    fn exit_of(
        &self,
        session: &str,
        entry_id: u64,
        child_id: u64,
    ) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.lock()
            .entries
            .get(session)
            .filter(|e| e.id == entry_id)
            .and_then(|e| e.child.as_ref())
            .filter(|c| c.child_id == child_id)
            .map(|c| c.exited.clone())
    }

    /// The session's private temp directory as a trim root, when it has one: everything in it is the session's.
    fn tmp_root_of(&self, session: &str) -> Vec<(PathBuf, Descend)> {
        let Some(root) = &self.0.opts.tmp_root else {
            return Vec::new();
        };
        match tmpdir::existing(root, session) {
            Ok(dir) => dir.map(|d| (d, Descend::All)).into_iter().collect(),
            Err(e) => {
                self.log(&format!("rpc: {session}: its temp directory not read: {e}"));
                Vec::new()
            }
        }
    }
}

/// Seconds as whole minutes, for a log line.
fn minutes(seconds: f64) -> u64 {
    let whole = Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or_default();
    whole.as_secs() / 60
}

/// The directories `entry` of `session` works in: its cwd, then the home the host recorded for it, each once.
pub(super) fn home_paths(state: &State, session: &str, entry: &Entry) -> Vec<String> {
    if entry.ephemeral() {
        return Vec::new();
    }
    let mut paths: Vec<String> = entry.spec.cwd.iter().cloned().collect();
    if let Some((home, _)) = state.known.get(session)
        && !paths.contains(home)
    {
        paths.push(home.clone());
    }
    paths
}

/// Of `paths`, those that are `session`'s alone, as trim roots that never descend into another checkout: each a
/// directory outside every repository's own checkout ([`trim::home_allowed`]) that no other session's cwd or home is,
/// lies in, or holds. Read under the state lock, so every other session the host knows is weighed.
pub(super) fn own_homes(
    state: &State,
    session: &str,
    paths: Vec<String>,
) -> Vec<(PathBuf, Descend)> {
    let mut others: Vec<PathBuf> = Vec::new();
    for (name, entry) in &state.entries {
        if name != session {
            others.extend(entry.spec.cwd.iter().map(|c| physical_path(Path::new(c))));
        }
    }
    for (name, (home, _)) in &state.known {
        if name != session {
            others.push(physical_path(Path::new(home)));
        }
    }
    let mut roots: BTreeMap<PathBuf, Descend> = BTreeMap::new();
    for path in paths {
        let path = physical_path(Path::new(&path));
        let shared = others
            .iter()
            .any(|o| o.starts_with(&path) || path.starts_with(o));
        if !shared && trim::home_allowed(&path) {
            roots.insert(path, Descend::OwnTree);
        }
    }
    roots.into_iter().collect()
}

/// Run the trim of `roots` on a blocking thread, awaited: a removal is file IO the runtime's workers must not do.
pub(super) async fn trim_off_lock(roots: Vec<(PathBuf, Descend)>) -> Result<Trimmed, Error> {
    tokio::task::spawn_blocking(move || {
        let mut out = Trimmed::default();
        for (root, descend) in roots {
            out.add(trim::trim(&root, descend));
        }
        out
    })
    .await
    .map_err(Error::internal)
}
