//! One admission pass over the processes directory ([`super::files`]): reconcile, price,
//! admit. Ported from the old overlord's `process.rs` `advance`, in strict FIFO.
//!
//! Reconcile: a request that is done or cancelled is its runner's to remove and is not charged; one whose runner's pid
//! is dead is removed here (nobody else would); one from a session its workspace does not know is cancelled (one whose
//! session cannot be read now is neither cancelled nor admitted this pass); a side file left without its request is
//! removed once old. Admitted requests are charged at the price their admit file
//! holds; the rest are priced now (a rank that landed since reprices them), by queued time, and
//! admitted in that order until the first that does not fit, which holds every one behind it.

use std::cmp::Ordering;
use std::path::Path;

use serde::Serialize;

use super::files::{
    AdmissionLock, Admit, Heartbeat, Listed, ListedDir, list_requests, remove_file,
    try_admission_lock, write_cancel, write_heartbeat,
};
use super::load::{Load, Priced, Ranked, load_of};
use super::measure::{HostLoad, LoadSource};
use super::pool::{Pool, Res, cost};

/// How old a side file without its request gets before the pass removes it: the runner removes its own at once.
pub const ORPHAN_MS: f64 = 60_000.0;

/// The request a rank is read for.
#[derive(Debug, Clone, Copy)]
pub struct RankRequest<'a> {
    pub cwd: &'a str,
    pub workspace: &'a str,
}

/// What a pass reads: the directory, the clock, the host and overlord's records.
pub struct PassDeps<'a> {
    pub dir: &'a Path,
    pub now_ms: f64,
    /// The host's cores and RAM; `None` turns the queue off.
    pub capacity: Option<Res>,
    /// `processes.enabled`.
    pub enabled: bool,
    /// Sessions in a turn on this host, each costing the pool its baseline (`working_sessions`).
    pub sessions: u32,
    /// The host's measured load (overlordd's sample, or the one its heartbeat carries).
    pub host: HostLoad,
    /// Whether `workspace` knows `agent`: its main session, a session, a special session; an error when its records cannot be read.
    pub known: &'a dyn Fn(&str, &str) -> Result<bool, overlord_core::Error>,
    pub alive: &'a dyn Fn(u32) -> bool,
    /// Kill a service's process group (its pid): the reaper's only destructive act. The panel's read-only view passes
    /// a no-op.
    pub kill: &'a dyn Fn(u32),
    /// Whether `ticket` is still open in `workspace`: a service whose ticket closed is reaped. Unreadable counts as
    /// open (`false` never kills).
    pub ticket_open: &'a dyn Fn(&str, &str) -> bool,
    /// The repository's ranked commands for a request (`process-footprint`).
    pub ranked_for: &'a dyn Fn(RankRequest<'_>) -> Vec<Ranked>,
}

impl std::fmt::Debug for PassDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassDeps")
            .field("dir", &self.dir)
            .field("now_ms", &self.now_ms)
            .field("capacity", &self.capacity)
            .field("enabled", &self.enabled)
            .field("agents", &self.sessions)
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

/// The rank that priced an entry, without its load (the entry's own).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct LoadBy {
    pub file: String,
    pub name: String,
    pub why: String,
}

/// One request as the page draws it, in TS's key order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProcessEntry {
    pub session: Option<String>,
    pub command: String,
    pub cwd: String,
    pub id: String,
    pub load: Load,
    #[serde(rename = "loadBy")]
    pub load_by: Option<LoadBy>,
    /// 1-based place in the queue; 0 while running.
    pub position: usize,
    pub running: bool,
    /// A declared long-lived service: exempt from the pool, shown in its own group.
    pub service: bool,
    #[serde(rename = "untrackedBy")]
    /// Who stopped tracking it, when the process keeps running (or runs now) but the pool no longer counts it.
    pub untracked_by: Option<String>,
    /// Epoch ms: admitted at while running, queued at while queued.
    pub since: f64,
    pub workspace: String,
}

/// One axis of the pool (see [`Pool`] for the formula): the host's total, macOS's reserve, the working sessions'
/// baseline, the queue's running builds at their price, the rest of what the Mac holds, what it measures in use, and
/// what is left for builds. `reserve + sessions + builds + other + left` is `total` unless the Mac is over its budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Axis {
    pub sessions: u64,
    pub builds: u64,
    pub left: u64,
    /// The host's measured use, `None` when unmeasured.
    #[schema(required = true)]
    pub measured: Option<u64>,
    /// The rest of what the Mac holds beyond the sessions' baseline and the queue's builds: macOS beyond its reserve
    /// (measured use includes the kernel and system daemons), other apps, work outside the queue, sessions above their
    /// baseline.
    pub other: u64,
    pub reserve: u64,
    pub total: u64,
}

/// The pool axis the head of the queue is short on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeldAxis {
    Cpu,
    Ram,
}

/// Why the first tracked entry still waiting does not start, as the pass decides it: nothing tracked behind it starts
/// either (the tracked queue is FIFO).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Held {
    /// Its price is more than the pool has left on `axis` (millicores or MiB) while something of the queue runs: it
    /// starts when enough ends.
    Room {
        id: String,
        #[schema(inline)]
        axis: HeldAxis,
        needs: u64,
        left: u64,
    },
    /// Whether its session belongs to its workspace could not be read this pass: it waits, and every entry behind it.
    Unread { id: String },
}

/// The queue: the pool, then running processes and the queue in admission order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProcessesView {
    pub sessions: u32,
    /// Millicores.
    pub cpu: Axis,
    /// The queue admits by the pool: on, and the host's capacity known.
    pub enabled: bool,
    pub entries: Vec<ProcessEntry>,
    /// Why the head of the queue waits; none when nothing tracked waits or the next pass starts it.
    pub held: Option<Held>,
    /// MiB.
    pub ram: Axis,
    /// Where the pool's numbers come from.
    pub source: LoadSource,
}

#[derive(Debug)]
struct Waiting<'a> {
    listed: &'a Listed,
    priced: Priced,
    /// Its session could not be read this pass: it waits, and holds every one behind it.
    held: bool,
}

#[derive(Debug)]
struct Running<'a> {
    listed: &'a Listed,
    admit: Admit,
}

/// What a pass would do, computed without writing: what to drop, and what to admit in which order.
#[derive(Debug)]
pub(super) struct QueuePlan<'a> {
    /// All requests observed, including ones neither running nor selected for admission.
    observed: &'a [Listed],
    /// Requests whose runner's pid is dead: removed.
    stale: Vec<&'a str>,
    /// Requests from a session their workspace does not know: cancelled.
    foreign: Vec<&'a str>,
    /// Services to reap (kill then remove): stopped, retired, or their ticket closed.
    kill: Vec<(&'a str, u32)>,
    heartbeat: Heartbeat,
    running: Vec<Running<'a>>,
    /// Declared services in start order: exempt from the pool, shown in their own group.
    services: Vec<&'a Listed>,
    /// Every request still waiting, in admission order.
    waiting: Vec<Waiting<'a>>,
    /// The head of `waiting` that fits the pool, with the admit each would get.
    admissions: Vec<Running<'a>>,
    /// Why the first tracked entry the admissions leave waits.
    held: Option<Held>,
}

/// The queue as the next pass would see it, writing nothing: what the panel draws.
pub fn process_view(deps: &PassDeps<'_>) -> ProcessesView {
    let observed = observe_queue(deps.dir);
    view_of(deps, plan_queue(deps, &observed), 0)
}

/// ICU's root collation of a process id (`[A-Za-z0-9._-]`), as `localeCompare` orders them: punctuation (`_` `-`
/// `.`) before digits before letters, letters case-blind first, then lowercase before uppercase.
pub fn locale_cmp(a: &str, b: &str) -> Ordering {
    fn primary(c: char) -> (u8, char) {
        match c {
            '_' => (0, '0'),
            '-' => (0, '1'),
            '.' => (0, '2'),
            '0'..='9' => (1, c),
            _ if c.is_ascii_alphabetic() => (2, c.to_ascii_lowercase()),
            _ => (3, c),
        }
    }
    let primaries = a.chars().map(primary).cmp(b.chars().map(primary));
    primaries.then_with(|| {
        a.chars()
            .map(|c| c.is_ascii_uppercase())
            .cmp(b.chars().map(|c| c.is_ascii_uppercase()))
    })
}

/// Normalize request order for comparison; directory iteration does not promise a stable order.
pub(super) fn observe_queue(dir: &Path) -> ListedDir {
    let mut listed = list_requests(dir);
    listed.requests.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    listed
}

pub(super) fn plan_queue<'a>(deps: &PassDeps<'_>, observed: &'a ListedDir) -> QueuePlan<'a> {
    let mut stale = Vec::new();
    let mut foreign = Vec::new();
    let mut kill = Vec::new();
    let mut running = Vec::new();
    let mut services = Vec::new();
    let mut waiting = Vec::new();
    for one in &observed.requests {
        if !(deps.alive)(one.request.pid) {
            stale.push(one.id.as_str());
            continue;
        }
        // A live runner owns its done or cancelled files. A cancelled service still needs the pass to stop it.
        if one.done || (one.cancelled && !one.request.service) {
            continue;
        }
        match place(deps, one) {
            Placement::Foreign => foreign.push(one.id.as_str()),
            Placement::Kill => kill.push((one.id.as_str(), one.request.pid)),
            Placement::Service => services.push(one),
            Placement::Running(admit) => running.push(Running { listed: one, admit }),
            Placement::Waiting { priced, held } => waiting.push(Waiting {
                listed: one,
                priced,
                held,
            }),
        }
    }
    waiting.sort_by(|a, b| {
        let (ra, rb) = (&a.listed.request, &b.listed.request);
        ra.at
            .total_cmp(&rb.at)
            .then_with(|| locale_cmp(&a.listed.id, &b.listed.id))
    });
    services.sort_by(|a, b| {
        a.request
            .at
            .total_cmp(&b.request.at)
            .then_with(|| locale_cmp(&a.id, &b.id))
    });
    let on = deps.enabled && deps.capacity.is_some();
    let (admissions, held) = admissions_of(deps, on, &running, &waiting);
    QueuePlan {
        observed: &observed.requests,
        stale,
        foreign,
        kill,
        heartbeat: Heartbeat {
            sessions: f64::from(deps.sessions),
            at_ms: deps.now_ms,
            enabled: on,
            host: deps.host,
        },
        running,
        services,
        waiting,
        admissions,
        held,
    }
}

/// Which of a [`QueuePlan`]'s lists one listed request goes to.
enum Placement {
    Foreign,
    Kill,
    Service,
    Running(Admit),
    Waiting { priced: Priced, held: bool },
}

/// Where a live `one` goes this pass. A request whose session the workspace cannot be asked about is kept as it is:
/// a service stays, an admitted run runs, anything else waits held, priced without the ranking.
fn place(deps: &PassDeps<'_>, one: &Listed) -> Placement {
    let request = &one.request;
    let known = match request.session.as_deref() {
        None => true,
        Some(session) => match (deps.known)(&request.workspace, session) {
            Ok(known) => known,
            Err(e) => {
                tracing::info!(
                    "processes: {}: whether {} knows {session} is unread, kept as it is: {}",
                    one.id,
                    request.workspace,
                    e.message()
                );
                return if request.service {
                    // Unreadable records keep a service rather than kill it on a transient read failure.
                    Placement::Service
                } else if let Some(admit) = one.admit.clone() {
                    Placement::Running(admit)
                } else {
                    Placement::Waiting {
                        priced: load_of(&request.command, &[]),
                        held: true,
                    }
                };
            }
        },
    };
    if request.service {
        let closed = request
            .ticket
            .as_deref()
            .is_some_and(|t| !(deps.ticket_open)(&request.workspace, t));
        // Retired, stopped, or its ticket closed: no runner of its own to act, so reap it here.
        return if !known || one.cancelled || closed {
            Placement::Kill
        } else {
            Placement::Service
        };
    }
    if !known {
        return Placement::Foreign;
    }
    if let Some(admit) = one.admit.clone() {
        return Placement::Running(admit);
    }
    let ranked = (deps.ranked_for)(RankRequest {
        cwd: &request.cwd,
        workspace: &request.workspace,
    });
    Placement::Waiting {
        priced: load_of(&request.command, &ranked),
        held: false,
    }
}

/// The head of `waiting` that fits the pool beside what runs, each with the admit it would get, and why the first
/// tracked entry left waits.
fn admissions_of<'a>(
    deps: &PassDeps<'_>,
    on: bool,
    running: &[Running<'_>],
    waiting: &[Waiting<'a>],
) -> (Vec<Running<'a>>, Option<Held>) {
    let mut pool = pool_of(deps, running);
    let mut admissions = Vec::new();
    // Why a tracked entry ahead already waited for the pool: the tracked run is FIFO, so every later tracked entry
    // waits behind it too, while a later untracked entry still starts at once.
    let mut blocked: Option<Held> = None;
    for Waiting {
        listed,
        priced,
        held,
    } in waiting
    {
        let untracked = listed.untracked.is_some();
        if *held {
            if !untracked {
                blocked.get_or_insert_with(|| Held::Unread {
                    id: listed.id.clone(),
                });
            }
            continue;
        }
        if untracked {
            // Untracked: starts at once, takes no slot. It never blocks on the pool or on the tracked queue ahead of it.
            admissions.push(Running {
                listed,
                admit: Admit {
                    at: deps.now_ms,
                    by: priced.by.clone(),
                    load: priced.load,
                },
            });
            continue;
        }
        if blocked.is_some() {
            continue;
        }
        let price = cost(priced.load);
        if on && !pool.fits(price) {
            blocked = Some(short_of(&pool, price, &listed.id));
            continue;
        }
        pool.hold(price, 0.0);
        admissions.push(Running {
            listed,
            admit: Admit {
                at: deps.now_ms,
                by: priced.by.clone(),
                load: priced.load,
            },
        });
    }
    (admissions, blocked)
}

/// Why `pool` does not fit a process of `price`: the first axis it is short on (CPU before memory), what it needs
/// there and what is left. Only for a price [`Pool::fits`] refused.
fn short_of(pool: &Pool, price: Res, id: &str) -> Held {
    let left = pool.left();
    let (axis, needs, left) = if price.cpu > left.cpu {
        (HeldAxis::Cpu, price.cpu, left.cpu)
    } else {
        (HeldAxis::Ram, price.ram, left.ram)
    };
    Held::Room {
        id: id.to_owned(),
        axis,
        needs,
        left,
    }
}

/// Carry `plan` out if the queue still matches; return the number of admissions written.
pub(super) fn apply_plan(dir: &Path, plan: &QueuePlan<'_>, kill: &dyn Fn(u32)) -> usize {
    let admitted = match try_admission_lock(dir) {
        Ok(Some(locked)) => apply_locked(dir, &locked, plan, kill),
        Ok(None) => 0,
        Err(e) => {
            tracing::info!("processes: admission lock: {e}");
            0
        }
    };
    if let Err(e) = write_heartbeat(dir, &plan.heartbeat) {
        tracing::info!("processes: heartbeat: {e}");
    }
    admitted
}

fn apply_locked(
    dir: &Path,
    locked: &AdmissionLock<'_>,
    plan: &QueuePlan<'_>,
    kill: &dyn Fn(u32),
) -> usize {
    // A force or dispatch claim outside the planned prefix can spend its remaining room. Recheck
    // the whole observation under the same lock as the permit writes, without rerunning pricing.
    let current = observe_queue(dir);
    if current.requests.as_slice() != plan.observed {
        return 0;
    }
    for id in &plan.stale {
        if let Err(e) = locked.remove(id) {
            tracing::info!("processes: remove stale request {id}: {e}");
        }
    }
    for id in &plan.foreign {
        if let Err(e) = write_cancel(dir, id) {
            tracing::info!("processes: cancel {id}: {e}");
        }
    }
    for (id, pid) in &plan.kill {
        kill(*pid);
        if let Err(e) = locked.remove(id) {
            tracing::info!("processes: remove stopped service {id}: {e}");
        }
    }
    for orphan in current.orphans {
        if plan.heartbeat.at_ms - orphan.mtime_ms > ORPHAN_MS {
            remove_file(dir, &orphan.name);
        }
    }
    let mut admitted = 0;
    for Running { listed, admit } in &plan.admissions {
        match locked.admit(&listed.id, admit) {
            Ok(true) => admitted += 1,
            // The plan's prefix was invalidated; the next pass rebuilds it from the winning decision.
            Ok(false) => break,
            Err(e) => {
                tracing::info!("processes: admit {}: {e}", listed.id);
                break;
            }
        }
    }
    admitted
}

fn pool_of(deps: &PassDeps<'_>, running: &[Running<'_>]) -> Pool {
    let mut pool = Pool::new(
        deps.capacity.unwrap_or(Res { cpu: 0, ram: 0 }),
        u64::from(deps.sessions),
        deps.host.measured(),
    );
    for Running { listed, admit } in running {
        if listed.untracked.is_some() {
            // Untracked: runs, but the pool no longer counts it.
            continue;
        }
        pool.hold(cost(admit.load), deps.now_ms - admit.at);
    }
    pool
}

fn entry(listed: &Listed, priced: &Priced, position: usize, since: f64) -> ProcessEntry {
    let untracked_by = listed.untracked.as_ref().map(|u| u.by.clone());
    let service = listed.request.service;
    let request = &listed.request;
    ProcessEntry {
        session: request.session.clone(),
        command: request.command.clone(),
        cwd: request.cwd.clone(),
        id: listed.id.clone(),
        load: priced.load,
        load_by: priced.by.as_ref().map(|by| LoadBy {
            file: by.file.clone(),
            name: by.name.clone(),
            why: by.why.clone(),
        }),
        position,
        running: position == 0 && !service,
        service,
        untracked_by,
        since,
        workspace: request.workspace.clone(),
    }
}

/// The queue once the first `admitted` of the plan's admissions were written.
fn view_of(deps: &PassDeps<'_>, plan: QueuePlan<'_>, admitted: usize) -> ProcessesView {
    // The ids a pass just admitted: an untracked one can be admitted past a tracked one ahead of it, so the admitted
    // ones are not simply the first `admitted` waiting entries.
    let admitted_ids: std::collections::HashSet<String> = plan
        .admissions
        .iter()
        .take(admitted)
        .map(|r| r.listed.id.clone())
        .collect();

    let mut running = plan.running;
    running.extend(plan.admissions.into_iter().take(admitted));
    let pool = pool_of(deps, &running);
    running.sort_by(|a, b| {
        a.admit
            .at
            .total_cmp(&b.admit.at)
            .then_with(|| locale_cmp(&a.listed.id, &b.listed.id))
    });

    let mut entries: Vec<ProcessEntry> = running
        .into_iter()
        .map(|Running { listed, admit }| {
            let since = admit.at;
            let priced = Priced {
                load: admit.load,
                by: admit.by,
            };
            entry(listed, &priced, 0, since)
        })
        .collect();
    // The waiting entries, minus the ones just admitted (an untracked one can be admitted past a tracked one ahead of
    // it, so their positions are not the first `admitted` ones).
    let mut waiting_seen = 0;
    entries.extend(
        plan.waiting
            .iter()
            .filter_map(|Waiting { listed, priced, .. }| {
                if admitted_ids.contains(listed.id.as_str()) {
                    return None;
                }
                waiting_seen += 1;
                Some(entry(listed, priced, waiting_seen, listed.request.at))
            }),
    );
    entries.extend(plan.services.into_iter().map(|listed| {
        let since = listed.request.at;
        entry(
            listed,
            &Priced {
                load: Load::None,
                by: None,
            },
            0,
            since,
        )
    }));
    let committed = pool.committed();
    let left = pool.left();
    let axis = |pick: fn(&Res) -> u64| Axis {
        sessions: pick(&pool.sessions),
        builds: pick(&pool.builds),
        left: pick(&left),
        measured: pool.measured.as_ref().map(pick),
        other: pick(&committed)
            .saturating_sub(pick(&pool.sessions))
            .saturating_sub(pick(&pool.builds)),
        reserve: if deps.capacity.is_none() {
            0
        } else {
            pick(&pool.reserved)
        },
        total: pick(&pool.capacity),
    };
    ProcessesView {
        sessions: deps.sessions,
        cpu: axis(|r| r.cpu),
        enabled: plan.heartbeat.enabled,
        entries,
        held: plan.held,
        ram: axis(|r| r.ram),
        source: deps.host.source(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::cell::Cell;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{
        Held, HeldAxis, PassDeps, ProcessEntry, ProcessesView, RankRequest, apply_plan, locale_cmp,
        observe_queue, plan_queue, process_view, view_of,
    };
    use crate::processes::files::{
        Admit, Heartbeat, Request, Untrack, list_requests, read_heartbeat, write_admit,
        write_cancel, write_done, write_request, write_untrack,
    };
    use crate::processes::load::{Load, Ranked};
    use crate::processes::measure::{HostLoad, LoadSource};
    use crate::processes::pool::Res;

    /// 10 cores and 32 GiB: a budget of 8.5 cores and 25.6 GiB with no session, the old tests' host.
    const HOST: Res = Res {
        cpu: 10_000,
        ram: 32_768,
    };
    const SMALL: Res = Res {
        cpu: 8000,
        ram: 16_384,
    };

    #[allow(clippy::unnecessary_wraps, reason = "the `known` seam's signature")]
    fn yes(_: &str, _: &str) -> Result<bool, overlord_core::Error> {
        Ok(true)
    }
    fn up(_: u32) -> bool {
        true
    }
    fn none(_: RankRequest<'_>) -> Vec<Ranked> {
        Vec::new()
    }
    fn no_kill(_: u32) {}
    fn open(_: &str, _: &str) -> bool {
        true
    }

    fn world(dir: &Path) -> PassDeps<'_> {
        PassDeps {
            dir,
            now_ms: 10_000.0,
            capacity: Some(HOST),
            enabled: true,
            sessions: 0,
            host: HostLoad::Unsampled,
            known: &yes,
            alive: &up,
            kill: &no_kill,
            ticket_open: &open,
            ranked_for: &none,
        }
    }

    fn process_pass(deps: &PassDeps<'_>) -> ProcessesView {
        let observed = observe_queue(deps.dir);
        let plan = plan_queue(deps, &observed);
        let admitted = apply_plan(deps.dir, &plan, deps.kill);
        view_of(deps, plan, admitted)
    }

    fn ask_with(dir: &Path, id: &str, command: &str, at: f64, f: impl FnOnce(&mut Request)) {
        let mut request = Request {
            session: Some("Ann".into()),
            at,
            command: command.into(),
            cwd: "/repo".into(),
            pid: 1,
            port: None,
            service: false,
            ticket: None,
            workspace: "/test/x".into(),
            on_move: None,
            claim_dispatch: false,
        };
        f(&mut request);
        write_request(dir, id, &request).unwrap();
    }

    fn ask(dir: &Path, id: &str, command: &str, at: f64) {
        ask_with(dir, id, command, at, |_| {});
    }

    fn admit(dir: &Path, id: &str, at: f64, load: Load) {
        assert!(write_admit(dir, id, &Admit { at, by: None, load }).unwrap());
    }

    #[test]
    fn a_planned_admission_cannot_revive_a_request_removed_while_pricing() {
        use crate::processes::files::{QueuedRemoval, remove_queued};
        let dir = tempfile::tempdir().unwrap();
        ask_with(dir.path(), "x1", "bun test", 1.0, |request| {
            request.claim_dispatch = true;
        });
        let ranked_for = |_: RankRequest<'_>| {
            assert_eq!(
                remove_queued(dir.path(), "x1").unwrap(),
                QueuedRemoval::Removed
            );
            Vec::new()
        };
        let result = process_pass(&PassDeps {
            ranked_for: &ranked_for,
            ..world(dir.path())
        });
        assert!(
            !result
                .entries
                .iter()
                .any(|entry| entry.id == "x1" && entry.running)
        );
        assert_eq!(admitted_ids(dir.path()), Vec::<String>::new());
    }

    fn admitted_ids(dir: &Path) -> Vec<String> {
        let mut ids: Vec<String> = list_requests(dir)
            .requests
            .into_iter()
            .filter(|r| r.admit.is_some())
            .map(|r| r.id)
            .collect();
        ids.sort();
        ids
    }

    fn places(entries: &[ProcessEntry]) -> Vec<(String, usize)> {
        entries.iter().map(|e| (e.id.clone(), e.position)).collect()
    }

    #[test]
    fn strict_fifo_the_first_that_does_not_fit_holds_every_one_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "cargo build", 2.0);
        ask(dir.path(), "c", "biome check", 3.0);
        let view = process_pass(&world(dir.path()));
        let got: Vec<(String, bool, usize)> = view
            .entries
            .iter()
            .map(|e| (e.id.clone(), e.running, e.position))
            .collect();
        assert_eq!(
            got,
            [
                ("a".into(), true, 0),
                ("b".into(), true, 0),
                ("c".into(), false, 1)
            ]
        );
    }

    #[test]
    fn the_view_says_which_entry_holds_the_queue_on_which_axis_by_the_pass_s_own_check() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "cargo build", 2.0);
        ask(dir.path(), "c", "biome check", 3.0);
        // Two heavies take 8 of the 8.5 cores the budget leaves: the light `c` needs 1 core, 0.5 is left.
        let held = Some(Held::Room {
            id: "c".into(),
            axis: HeldAxis::Cpu,
            needs: 1000,
            left: 500,
        });
        assert_eq!(process_pass(&world(dir.path())).held, held);
        assert_eq!(process_view(&world(dir.path())).held, held);

        // Plenty of cores, 12 GiB of memory to spend: the second heavy is short on memory alone.
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        let view = process_pass(&PassDeps {
            capacity: Some(Res {
                cpu: 32_000,
                ram: 16_384,
            }),
            ..world(dir.path())
        });
        assert_eq!(
            view.held,
            Some(Held::Room {
                id: "b".into(),
                axis: HeldAxis::Ram,
                needs: 8192,
                left: 4096,
            })
        );
        assert_eq!(view.ram.left, 4096);
    }

    #[test]
    fn nothing_holds_the_queue_when_everything_fits_or_the_queue_is_off() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        assert_eq!(process_pass(&world(dir.path())).held, None);
        // Read-only, the head the next pass admits is not held either.
        ask(dir.path(), "b", "biome check", 2.0);
        assert_eq!(process_view(&world(dir.path())).held, None);

        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        let off = process_pass(&PassDeps {
            capacity: Some(SMALL),
            enabled: false,
            ..world(dir.path())
        });
        assert_eq!(off.held, None);
    }

    #[test]
    fn a_heavy_that_does_not_fit_blocks_a_light_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        ask(dir.path(), "c", "biome check", 3.0);
        process_pass(&PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a"]);
    }

    #[test]
    fn an_empty_pool_admits_one_heavy_on_a_tiny_host_and_nothing_more() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "biome check", 2.0);
        process_pass(&PassDeps {
            capacity: Some(Res {
                cpu: 2000,
                ram: 4096,
            }),
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a"]);
    }

    #[test]
    fn an_admitted_request_is_charged_at_its_admit_price() {
        let dir = tempfile::tempdir().unwrap();
        let heavy = |_: RankRequest<'_>| {
            vec![Ranked {
                file: "justfile".into(),
                load: Load::Heavy,
                name: "lint".into(),
                why: String::new(),
            }]
        };
        ask(dir.path(), "a", "just lint", 1.0);
        admit(dir.path(), "a", 5.0, Load::Light);
        ask(dir.path(), "b", "bun test", 2.0);
        process_pass(&PassDeps {
            capacity: Some(SMALL),
            ranked_for: &heavy,
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a", "b"]);
    }

    #[test]
    fn a_rank_that_lands_reprices_a_queued_request_before_admission() {
        let dir = tempfile::tempdir().unwrap();
        let cap = Some(Res {
            cpu: 8000,
            ram: 14_336,
        });
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "just fmt", 2.0);
        process_pass(&PassDeps {
            capacity: cap,
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a"]);
        let light = |_: RankRequest<'_>| {
            vec![Ranked {
                file: "justfile".into(),
                load: Load::Light,
                name: "fmt".into(),
                why: "formatting".into(),
            }]
        };
        let view = process_pass(&PassDeps {
            capacity: cap,
            ranked_for: &light,
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a", "b"]);
        let b = view.entries.iter().find(|e| e.id == "b").unwrap();
        let by = b.load_by.as_ref().unwrap();
        assert_eq!(
            (by.file.as_str(), by.name.as_str(), by.why.as_str()),
            ("justfile", "fmt", "formatting")
        );
    }

    #[test]
    fn a_failed_admit_leaves_the_request_queued_and_stops_the_pass() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "biome check", 1.0);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let view = process_pass(&world(dir.path()));
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let running: Vec<bool> = view.entries.iter().map(|e| e.running).collect();
        assert_eq!(running, [false]);
        assert_eq!(admitted_ids(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn off_everything_is_admitted_and_the_heartbeat_says_so() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        let view = process_pass(&PassDeps {
            capacity: Some(Res {
                cpu: 2000,
                ram: 4096,
            }),
            enabled: false,
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a", "b"]);
        assert!(!view.enabled);
        assert_eq!(
            read_heartbeat(dir.path()),
            Some(Heartbeat {
                sessions: 0.0,
                at_ms: 10_000.0,
                enabled: false,
                host: HostLoad::Unsampled,
            })
        );
    }

    #[test]
    fn no_capacity_reading_the_queue_is_off() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        process_pass(&PassDeps {
            capacity: None,
            ..world(dir.path())
        });
        assert!(!read_heartbeat(dir.path()).unwrap().enabled);
        assert_eq!(admitted_ids(dir.path()), ["a"]);
    }

    #[test]
    fn a_forced_request_runs_over_a_full_pool_and_leaves_the_others_order() {
        let dir = tempfile::tempdir().unwrap();
        let deps = PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        };
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        ask(dir.path(), "c", "bun test", 3.0);
        process_pass(&deps);
        assert_eq!(admitted_ids(dir.path()), ["a"]);
        // The panel's force: an admit file for the last in line.
        admit(dir.path(), "c", 5.0, Load::Heavy);
        let view = process_pass(&deps);
        assert_eq!(admitted_ids(dir.path()), ["a", "c"]);
        assert_eq!(view.cpu.builds, 8000);
        assert_eq!(
            places(&view.entries),
            [("c".into(), 0), ("a".into(), 0), ("b".into(), 1)]
        );
    }

    #[test]
    fn forcing_an_unselected_heavy_during_pricing_invalidates_the_pass() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "head", "bun test", 1.0);
        ask(dir.path(), "tail", "cargo build", 2.0);
        let deps = PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        };
        // One heavy fits on SMALL. The old observation selects head, never tail.
        assert_eq!(
            process_view(&deps).held,
            Some(Held::Room {
                id: "tail".into(),
                axis: HeldAxis::Cpu,
                needs: 4000,
                left: 2800,
            })
        );
        let probes = Cell::new(0);
        let ranked_for = |_: RankRequest<'_>| {
            let count = probes.get();
            probes.set(count + 1);
            if count == 0 {
                // Commit through the same locked writer as the panel's force handler.
                admit(dir.path(), "tail", 5.0, Load::Heavy);
            }
            Vec::new()
        };
        process_pass(&PassDeps {
            ranked_for: &ranked_for,
            ..deps
        });
        assert_eq!(admitted_ids(dir.path()), ["tail"]);
        assert_eq!(probes.get(), 2);
        assert_eq!(read_heartbeat(dir.path()).unwrap().at_ms, deps.now_ms);

        let refreshed = process_pass(&deps);
        assert_eq!(
            refreshed.held,
            Some(Held::Room {
                id: "head".into(),
                axis: HeldAxis::Cpu,
                needs: 4000,
                left: 2800,
            })
        );
        assert_eq!(refreshed.cpu.builds, 4000);
        assert_eq!(admitted_ids(dir.path()), ["tail"]);
        write_done(dir.path(), "tail", 0);
        process_pass(&deps);
        assert_eq!(admitted_ids(dir.path()), ["head", "tail"]);
    }

    #[test]
    fn done_and_cancelled_requests_are_left_to_their_runner_and_not_charged() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "done", "bun test", 1.0);
        admit(dir.path(), "done", 2.0, Load::Heavy);
        write_done(dir.path(), "done", 0);
        ask(dir.path(), "gone", "bun test", 2.0);
        write_cancel(dir.path(), "gone").unwrap();
        ask(dir.path(), "next", "bun test", 3.0);
        let view = process_pass(&PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        });
        let ids: Vec<&str> = view.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["next"]);
        assert!(dir.path().join("done.request.json").exists());
        assert_eq!(admitted_ids(dir.path()), ["done", "next"]);
    }

    #[test]
    fn a_dead_runner_s_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let alive = |pid: u32| pid != 99;
        ask_with(dir.path(), "dead", "bun test", 1.0, |r| r.pid = 99);
        admit(dir.path(), "dead", 2.0, Load::Heavy);
        ask_with(dir.path(), "finished", "bun test", 2.0, |r| r.pid = 99);
        write_done(dir.path(), "finished", 0);
        ask_with(dir.path(), "cancelled", "bun test", 3.0, |r| r.pid = 99);
        write_cancel(dir.path(), "cancelled").unwrap();
        process_pass(&PassDeps {
            alive: &alive,
            ..world(dir.path())
        });
        let listed = list_requests(dir.path());
        assert_eq!(listed.requests, []);
        assert_eq!(listed.orphans, []);
    }

    #[test]
    fn a_session_its_workspace_does_not_know_is_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let known = |_: &str, session: &str| Ok(session == "Ann");
        ask(dir.path(), "ann", "bun test", 1.0);
        ask_with(dir.path(), "ghost", "bun test", 2.0, |r| {
            r.session = Some("Ghost".into());
        });
        process_pass(&PassDeps {
            known: &known,
            ..world(dir.path())
        });
        let listed = list_requests(dir.path()).requests;
        let ghost = listed.iter().find(|r| r.id == "ghost").unwrap();
        assert!(ghost.cancelled);
        assert!(ghost.admit.is_none());
        let cancelled: Vec<&str> = listed
            .iter()
            .filter(|r| r.cancelled)
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(cancelled, ["ghost"]);
    }

    #[test]
    fn a_session_whose_records_cannot_be_read_is_never_cancelled_nor_admitted() {
        let dir = tempfile::tempdir().unwrap();
        let unread = |_: &str, _: &str| Err(overlord_core::Error::internal("database is locked"));
        ask(dir.path(), "running", "bun test", 1.0);
        admit(dir.path(), "running", 2.0, Load::Heavy);
        ask(dir.path(), "waiting", "ls", 3.0);
        let view = process_pass(&PassDeps {
            known: &unread,
            ..world(dir.path())
        });
        assert_eq!(
            view.held,
            Some(Held::Unread {
                id: "waiting".into()
            })
        );
        let listed = list_requests(dir.path()).requests;
        assert!(listed.iter().all(|r| !r.cancelled), "{listed:?}");
        assert_eq!(admitted_ids(dir.path()), ["running"]);
        process_pass(&world(dir.path()));
        assert_eq!(admitted_ids(dir.path()), ["running", "waiting"]);
    }

    #[test]
    fn a_service_whose_records_cannot_be_read_is_kept_not_killed() {
        let dir = tempfile::tempdir().unwrap();
        let unread = |_: &str, _: &str| Err(overlord_core::Error::internal("database is locked"));
        let killed = std::cell::RefCell::new(Vec::new());
        let kill = |pid: u32| killed.borrow_mut().push(pid);
        ask_with(dir.path(), "svc", "bun run dev", 1.0, |r| {
            r.service = true;
            r.pid = 77;
        });
        let view = process_pass(&PassDeps {
            known: &unread,
            kill: &kill,
            ..world(dir.path())
        });
        assert!(killed.borrow().is_empty());
        assert_eq!(view.entries.len(), 1);
        assert!(view.entries[0].service);
        assert_eq!(list_requests(dir.path()).requests.len(), 1);
    }

    #[test]
    fn ids_order_as_icu_root_collation_does_punctuation_digits_then_letters_lowercase_first() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        for (a, b, want) in [
            ("_", "-", Less),
            ("-", ".", Less),
            (".", "0", Less),
            ("0", "a", Less),
            ("a", "B", Less),
            ("a", "A", Less),
            ("A", "b", Less),
            ("b1", "b1", Equal),
            ("ab", "a", Greater),
        ] {
            assert_eq!(locale_cmp(a, b), want, "{a} against {b}");
        }
    }

    #[test]
    fn services_started_together_list_by_id_and_a_queue_ties_by_id_too() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["b.r1", "a.r2", "a.r1"] {
            ask_with(dir.path(), id, "bun run dev", 5.0, |r| r.service = true);
        }
        let view = process_pass(&world(dir.path()));
        let ids: Vec<&str> = view.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["a.r1", "a.r2", "b.r1"]);
    }

    #[test]
    fn a_side_file_without_its_request_is_removed_once_old() {
        let dir = tempfile::tempdir().unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
            * 1000.0;
        let deps = PassDeps {
            now_ms,
            ..world(dir.path())
        };
        ask(dir.path(), "late", "bun test", 1.0);
        admit(dir.path(), "late", 1.0, Load::Light);
        fs::remove_file(dir.path().join("late.request.json")).unwrap();
        process_pass(&deps);
        let late = dir.path().join("late.admit");
        assert!(late.exists());
        let old = SystemTime::now() - Duration::from_secs(120);
        fs::File::options()
            .write(true)
            .open(&late)
            .unwrap()
            .set_modified(old)
            .unwrap();
        process_pass(&deps);
        assert!(!late.exists());
    }

    #[test]
    fn the_view_draws_the_queue_without_admitting_or_writing() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 7.0);
        let view = process_view(&world(dir.path()));
        assert_eq!(
            serde_json::to_value(&view.entries).unwrap(),
            serde_json::json!([{
                "session": "Ann",
                "command": "bun test",
                "cwd": "/repo",
                "id": "a",
                "load": "heavy",
                "loadBy": null,
                "position": 1,
                "running": false,
                "service": false,
                "untrackedBy": null,
                "since": 7.0,
                "workspace": "/test/x",
            }])
        );
        assert_eq!(admitted_ids(dir.path()), Vec::<String>::new());
        assert_eq!(read_heartbeat(dir.path()), None);
    }

    #[test]
    fn the_pool_s_numbers_reserve_sessions_builds_left() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        let view = process_pass(&PassDeps {
            sessions: 4,
            ..world(dir.path())
        });
        let axis = |a: super::Axis| {
            (
                a.sessions, a.builds, a.left, a.reserve, a.total, a.other, a.measured,
            )
        };
        assert_eq!(axis(view.cpu), (1000, 4000, 3500, 1500, 10_000, 0, None));
        assert_eq!(axis(view.ram), (3072, 8192, 14_951, 6553, 32_768, 0, None));
        assert_eq!(view.source, LoadSource::Unsampled);
    }

    #[test]
    fn a_mac_busy_outside_the_queue_admits_by_what_it_measures_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "bun test", 2.0);
        // 6 cores and 12 GiB busy elsewhere: declared alone would admit both heavies on HOST.
        let busy = HostLoad::Measured {
            cpu: 6000,
            ram: 12_288,
        };
        let view = process_pass(&PassDeps {
            host: busy,
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a"]);
        assert_eq!(view.source, LoadSource::Measured);
        // a, admitted this pass, is not in the measure yet: committed = 6000 + 4000, of 10000 − 1500.
        assert_eq!(
            (
                view.cpu.measured,
                view.cpu.builds,
                view.cpu.other,
                view.cpu.left
            ),
            (Some(6000), 4000, 6000, 0)
        );
        assert_eq!(read_heartbeat(dir.path()).unwrap().host, busy);
    }

    #[test]
    fn a_build_that_ran_long_enough_is_not_counted_twice() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        admit(dir.path(), "a", 0.0, Load::Heavy);
        ask(dir.path(), "b", "bun test", 2.0);
        // The heavy `a` shows in full in what the host measures, beside half a core of everything else.
        let view = process_pass(&PassDeps {
            now_ms: 600_000.0,
            host: HostLoad::Measured {
                cpu: 4500,
                ram: 9216,
            },
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a", "b"]);
        assert_eq!((view.cpu.builds, view.cpu.other), (8000, 500));
    }

    #[test]
    fn a_mac_kept_full_outside_the_queue_still_runs_one_of_its_processes() {
        let dir = tempfile::tempdir().unwrap();
        ask(dir.path(), "a", "bun test", 1.0);
        ask(dir.path(), "b", "ls", 2.0);
        process_pass(&PassDeps {
            host: HostLoad::Measured {
                cpu: 10_000,
                ram: 32_000,
            },
            ..world(dir.path())
        });
        assert_eq!(admitted_ids(dir.path()), ["a"]);
    }

    #[test]
    fn a_declared_service_holds_no_slot_and_never_blocks_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        ask_with(dir.path(), "svc", "bun run dev", 1.0, |r| r.service = true);
        ask(dir.path(), "heavy", "cargo build", 2.0);
        let view = process_pass(&PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        });
        let svc = view.entries.iter().find(|e| e.id == "svc").unwrap();
        assert!(svc.service);
        assert!(!svc.running);
        assert_eq!(admitted_ids(dir.path()), ["heavy"]);
        assert!(!dir.path().join("svc.admit").exists());
        assert!(dir.path().join("svc.request.json").exists());
    }

    #[test]
    fn untracking_a_running_process_frees_its_slot_for_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let deps = PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        };
        ask(dir.path(), "a", "cargo build", 1.0);
        ask(dir.path(), "b", "cargo build", 2.0);
        process_pass(&deps);
        assert_eq!(admitted_ids(dir.path()), ["a"]);
        write_untrack(
            dir.path(),
            "a",
            &Untrack {
                at: 5.0,
                by: "user".into(),
            },
        )
        .unwrap();
        let view = process_pass(&deps);
        assert_eq!(admitted_ids(dir.path()), ["a", "b"]);
        let a = view.entries.iter().find(|e| e.id == "a").unwrap();
        assert_eq!(a.untracked_by.as_deref(), Some("user"));
        assert!(a.running);
        assert_eq!(view.cpu.builds, 4000);
    }

    #[test]
    fn an_untracked_entry_behind_a_tracked_one_that_will_not_fit_still_starts() {
        let dir = tempfile::tempdir().unwrap();
        // Two tracked heavies already running leave no room: the pool is full.
        ask(dir.path(), "run1", "bun test", 0.0);
        ask(dir.path(), "run2", "bun test", 0.0);
        admit(dir.path(), "run1", 0.0, Load::Heavy);
        admit(dir.path(), "run2", 0.0, Load::Heavy);
        // A tracked heavy that cannot fit, and an untracked entry behind it.
        ask(dir.path(), "r", "cargo build", 1.0);
        ask(dir.path(), "u", "bun test", 2.0);
        write_untrack(
            dir.path(),
            "u",
            &Untrack {
                at: 2.0,
                by: "user".into(),
            },
        )
        .unwrap();
        let view = process_pass(&PassDeps {
            capacity: Some(SMALL),
            ..world(dir.path())
        });
        // The untracked `u` starts despite the full pool and the blocked tracked `r` ahead of it; `r` keeps waiting.
        assert_eq!(admitted_ids(dir.path()), ["run1", "run2", "u"]);
        let u = view.entries.iter().find(|e| e.id == "u").unwrap();
        assert!(u.running);
        assert_eq!(u.untracked_by.as_deref(), Some("user"));
        let r = view.entries.iter().find(|e| e.id == "r").unwrap();
        assert!(!r.running);
        assert!(r.untracked_by.is_none());
    }

    #[test]
    fn known_untracked_entries_pass_an_unreadable_tracked_entry() {
        let dir = tempfile::tempdir().unwrap();
        for (i, id) in ["unread", "tracked", "skip", "untracked"]
            .into_iter()
            .enumerate()
        {
            ask_with(
                dir.path(),
                id,
                "bun test",
                f64::from(u32::try_from(i).unwrap()),
                |r| {
                    r.session = Some(id.to_owned());
                },
            );
        }
        for id in ["skip", "untracked"] {
            write_untrack(
                dir.path(),
                id,
                &Untrack {
                    at: 5.0,
                    by: "user".into(),
                },
            )
            .unwrap();
        }
        let known = |_: &str, session: &str| match session {
            "unread" | "skip" => Err(overlord_core::Error::internal("test store unavailable")),
            _ => Ok(true),
        };
        let view = process_pass(&PassDeps {
            known: &known,
            ..world(dir.path())
        });
        assert_eq!(
            view.held,
            Some(Held::Unread {
                id: "unread".into()
            })
        );
        assert_eq!(admitted_ids(dir.path()), ["untracked"]);
    }

    #[test]
    fn a_service_whose_ticket_closed_is_reaped_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        ask_with(dir.path(), "svc", "bun run dev", 1.0, |r| {
            r.service = true;
            r.ticket = Some("s1".into());
        });
        let killed = std::cell::Cell::new(0u32);
        let ticket_open = |_: &str, ticket: &str| ticket != "s1";
        let kill = |pid: u32| killed.set(pid);
        process_pass(&PassDeps {
            kill: &kill,
            ticket_open: &ticket_open,
            ..world(dir.path())
        });
        assert_eq!(killed.get(), 1);
        assert_eq!(list_requests(dir.path()).requests, []);
    }
}
