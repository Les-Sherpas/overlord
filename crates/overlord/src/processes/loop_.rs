//! overlordd's admission loop: one pass a second until stop, each awaited (the daemon's `run_loop`), so two passes
//! never write the directory at once. A pass that fails is logged and the next one runs.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;

use super::files::{processes_dir, s_to_ms};
use super::host::{alive, kill_group, known_session, processes_enabled, working_sessions};
use super::measure::{HostLoad, HostSampler, LoadMeter};
use super::pass::{PassDeps, process_pass};
use super::pool::{Res, capacity_override, host_capacity_with};
use crate::daemon::Loop;
use crate::daemon::compose::Runtime;
use crate::footprint::ranked_for::{DoorOptions, FootprintDoor, git_root_of};
use crate::footprint::runner::Runner;
use crate::rpc::backend::Backend;

/// Seconds between two passes: a queued process waits at most this for its admit once room frees.
pub const PASS_SECONDS: u64 = 1;
/// How often the pass asks the session host which sessions are in a turn: it asks about every home.
pub const COUNT_MS: f64 = 10_000.0;

/// One admission pass, as the loop runs it.
pub trait AdmissionPass: Send {
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>>;
}

/// `processLoop`: `pass` once a second; a failure is logged as `overlordd: processes: <why>`.
pub struct ProcessLoop {
    pass: Box<dyn AdmissionPass>,
}

impl std::fmt::Debug for ProcessLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessLoop").finish_non_exhaustive()
    }
}

impl ProcessLoop {
    pub fn new(pass: Box<dyn AdmissionPass>) -> ProcessLoop {
        ProcessLoop { pass }
    }

    /// overlordd's loop: its own connection, the host's capacity read once, its load sampled each pass, and the
    /// footprint door over `footprint`.
    pub fn overlordd(rt: &Runtime, footprint: &Runner) -> Result<ProcessLoop, Error> {
        let clock = Arc::clone(&rt.clock);
        let now_clock = Arc::clone(&clock);
        let exec: Arc<dyn overlord_core::Exec> =
            Arc::new(overlord_core::exec::RealExec::new(rt.env.clone()));
        // Each request's repository has its commands ranked by a model, asked again only when their files move.
        let door = FootprintDoor::new(DoorOptions {
            want: Some(footprint.want_fn()),
            running: footprint.running_fn(),
            now: Arc::new(move || now_clock.now()),
            root_of: git_root_of(exec),
        });
        // Measured on a Mac whose capacity is its own; a set capacity is not this host's to measure against.
        let set = capacity_override(&rt.env);
        let host = if cfg!(target_os = "macos") && set.is_none() {
            if let Some(sampler) = HostSampler::new() {
                HostMeter::Measuring(LoadMeter::new(Box::new(sampler)))
            } else {
                tracing::info!(
                    "overlordd: processes: the host's load is unreadable: declared loads only"
                );
                HostMeter::Unreadable
            }
        } else {
            HostMeter::Declared
        };
        Ok(ProcessLoop::new(Box::new(DaemonPass {
            db: Arc::new(Mutex::new((rt.open_db)()?)),
            env: rt.env.clone(),
            clock,
            rpc: Arc::clone(&rt.rpc),
            capacity: host_capacity_with(set),
            dir: processes_dir(StateDir::resolve(&rt.env)?.path()),
            door,
            count: SessionCount::default(),
            host,
            measured: false,
        })))
    }
}

/// How the pass learns the host's load.
#[derive(Debug)]
enum HostMeter {
    Measuring(LoadMeter),
    /// The sampler could not start.
    Unreadable,
    /// Not measured by design.
    Declared,
}

impl Loop for ProcessLoop {
    fn name(&self) -> &'static str {
        "processes"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(PASS_SECONDS)
    }

    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            if let Err(e) = self.pass.pass().await {
                tracing::info!("overlordd: processes: {}", e.message());
            }
        })
    }
}

/// How many sessions are in a turn, read from the session host at most every [`COUNT_MS`] (it asks about every home);
/// the last count stays when a read fails.
#[derive(Debug, Default)]
struct SessionCount {
    sessions: u32,
    /// Epoch ms of the last read.
    counted: f64,
}

impl SessionCount {
    async fn refresh(&mut self, now_ms: f64, rpc: &dyn Backend) -> u32 {
        if now_ms - self.counted >= COUNT_MS {
            self.counted = now_ms;
            match working_sessions(rpc).await {
                Ok(n) => self.sessions = u32::try_from(n).unwrap_or(u32::MAX),
                Err(e) => tracing::info!(
                    "overlordd: processes: working sessions unknown, {} kept: {}",
                    self.sessions,
                    e.message()
                ),
            }
        }
        self.sessions
    }
}

/// Whether `ticket` of `workspace` is open: one with no record, or whose record cannot be read, is.
fn ticket_open(db: &Db, workspace: &str, ticket: &str) -> bool {
    crate::store::tickets::record_of(db, workspace, ticket).map_or(true, |t| t.is_open())
}

/// overlordd's pass: count the sessions in a turn every [`COUNT_MS`], sample the host, then admit what fits.
struct DaemonPass {
    db: Arc<Mutex<Db>>,
    env: Env,
    clock: Arc<dyn Clock>,
    rpc: Arc<dyn Backend>,
    capacity: Option<Res>,
    dir: PathBuf,
    door: FootprintDoor,
    count: SessionCount,
    host: HostMeter,
    /// Whether the last pass measured the host: a read that stops is logged once, when it stops (the first pass, the
    /// sampler still warming up, is not).
    measured: bool,
}

impl AdmissionPass for DaemonPass {
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        Box::pin(async move {
            let now_ms = s_to_ms(self.clock.now());
            // Sessions in a turn cost the pool their baseline.
            let sessions = self.count.refresh(now_ms, self.rpc.as_ref()).await;
            let host = match &mut self.host {
                HostMeter::Measuring(meter) => meter.read(now_ms),
                HostMeter::Unreadable => HostLoad::Unsampled,
                HostMeter::Declared => HostLoad::Declared,
            };
            let measured = host.measured().is_some();
            if self.measured && !measured {
                tracing::info!(
                    "overlordd: processes: the host's load is unread: declared loads only until it reads"
                );
            }
            self.measured = measured;
            let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let door = &self.door;
            process_pass(&PassDeps {
                dir: &self.dir,
                now_ms,
                capacity: self.capacity,
                enabled: processes_enabled(&self.env),
                sessions,
                host,
                known: &|workspace, session| known_session(&db, workspace, session),
                alive: &alive,
                kill: &kill_group,
                ticket_open: &|workspace, ticket| ticket_open(&db, workspace, ticket),
                ranked_for: &|request| door.ranked_for(&db, request),
            });
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    //! The loop's pacing is the daemon's `run_loop`; what is the loop's own is its
    //! interval and that a failing pass does not end it.
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use overlord_core::Error;

    use super::{AdmissionPass, COUNT_MS, ProcessLoop, SessionCount, ticket_open};
    use crate::daemon::Loop;
    use crate::rpc::fake::{FakeHost, FakeRpc};
    struct Counting(Arc<AtomicUsize>);

    impl AdmissionPass for Counting {
        fn pass(&mut self) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
            let passes = self.0.fetch_add(1, Ordering::SeqCst) + 1;
            Box::pin(async move {
                if passes == 1 {
                    return Err(Error::internal("disk full"));
                }
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn a_pass_a_second_and_a_failing_pass_does_not_end_the_loop() {
        let passes = Arc::new(AtomicUsize::new(0));
        let mut each = ProcessLoop::new(Box::new(Counting(Arc::clone(&passes))));
        assert_eq!(each.name(), "processes");
        for _ in 0..3 {
            each.pass().await;
            assert_eq!(each.interval(), Duration::from_secs(1));
        }
        assert_eq!(passes.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn the_count_asks_the_host_every_ten_seconds_and_keeps_its_last_answer_when_it_fails() {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().child("Ann").settled = Some(false);
        let host = FakeHost::of(Arc::clone(&rpc));
        let mut count = SessionCount::default();
        let t = 100_000.0;
        assert_eq!(count.refresh(t, &host).await, 1);
        rpc.lock().unwrap().child("Bob").settled = Some(false);
        assert_eq!(count.refresh(t + COUNT_MS - 1.0, &host).await, 1);
        assert_eq!(count.refresh(t + COUNT_MS, &host).await, 2);
        assert_eq!(
            count.refresh(t + 2.0 * COUNT_MS, &FakeHost::down()).await,
            2
        );
    }

    #[test]
    fn a_ticket_with_no_record_is_open_and_a_closed_one_is_not() {
        let db = overlord_db::testdb();
        crate::store::workspaces::init_workspace(
            &db,
            "/k",
            "Lead",
            1.0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        for (slug, closed) in [("open", "NULL"), ("shut", "5")] {
            db.conn()
                .execute(
                    &format!(
                        "INSERT INTO subjects (workspace, slug, created_ts, closed_ts) VALUES ('/k', '{slug}', 1, {closed})"
                    ),
                    [],
                )
                .unwrap();
        }
        assert!(ticket_open(&db, "/k", "unknown"));
        assert!(ticket_open(&db, "/k", "open"));
        assert!(!ticket_open(&db, "/k", "shut"));
    }
}
