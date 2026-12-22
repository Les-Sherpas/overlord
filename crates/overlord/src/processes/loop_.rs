//! overlordd's admission loop: one pass a second until stop, each awaited (the daemon's `run_loop`), so two passes
//! never write the directory at once. A pass that fails is logged and the next one runs.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;

use super::files::{processes_dir, s_to_ms};
use super::host::{alive, kill_group, known_session, processes_enabled, working_sessions};
use super::load::Ranked;
use super::measure::HostLoad;
use super::pass::{PassDeps, RankRequest, apply_plan, plan_queue};
use super::pool::{Res, capacity_override, host_capacity_with};
use crate::daemon::Loop;
use crate::locks::lock;
use crate::rpc::backend::Backend;

/// Seconds between two passes: a queued process waits at most this for its admit once room frees.
pub const PASS_SECONDS: u64 = 1;
/// How often the pass asks the session host which sessions are in a turn: it asks about every home.
pub const COUNT_MS: f64 = 10_000.0;

/// What ranks a request's repository's commands by load, over the pass's connection: overlordd's footprint door.
pub type RankedFor = Box<dyn Fn(&Db, RankRequest<'_>) -> Vec<Ranked> + Send + Sync>;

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

    /// overlordd's loop over its own connection (`open_db`'s): the host's
    /// capacity read once, and each request's commands ranked by `ranked_for`.
    pub fn overlordd(
        env: &Env,
        clock: Arc<dyn Clock>,
        rpc: Arc<dyn Backend>,
        open_db: &dyn Fn() -> Result<Db, Error>,
        ranked_for: RankedFor,
    ) -> Result<ProcessLoop, Error> {
        let set = capacity_override(env);
        Ok(ProcessLoop::new(Box::new(DaemonPass {
            work: Arc::new(PassWork {
                db: Mutex::new(open_db()?),
                env: env.clone(),
                capacity: host_capacity_with(set),
                dir: processes_dir(StateDir::resolve(env)?.path()),
                ranked_for,
            }),
            clock,
            rpc,
            count: SessionCount::default(),
        })))
    }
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

/// overlordd's pass: count the sessions in a turn every [`COUNT_MS`], then admit what fits.
struct DaemonPass {
    work: Arc<PassWork>,
    clock: Arc<dyn Clock>,
    rpc: Arc<dyn Backend>,
    count: SessionCount,
}

struct PassWork {
    db: Mutex<Db>,
    env: Env,
    capacity: Option<Res>,
    dir: PathBuf,
    ranked_for: RankedFor,
}

impl PassWork {
    fn run(&self, now_ms: f64, sessions: u32) {
        let enabled = processes_enabled(&self.env);
        let plan = {
            let db = lock(&self.db);
            plan_queue(&PassDeps {
                dir: &self.dir,
                now_ms,
                capacity: self.capacity,
                enabled,
                sessions,
                host: HostLoad::Declared,
                known: &|workspace, session| known_session(&db, workspace, session),
                alive: &alive,
                kill: &kill_group,
                ticket_open: &|workspace, ticket| ticket_open(&db, workspace, ticket),
                ranked_for: &|request| (self.ranked_for)(&db, request),
            })
        };
        // Applying can wait on the runners' admission file lock and needs no database reads.
        apply_plan(&self.dir, &plan, &kill_group);
    }
}

impl AdmissionPass for DaemonPass {
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        Box::pin(async move {
            let now_ms = s_to_ms(self.clock.now());
            // Sessions in a turn cost the pool their baseline.
            let sessions = self.count.refresh(now_ms, self.rpc.as_ref()).await;
            let work = Arc::clone(&self.work);
            tokio::task::spawn_blocking(move || work.run(now_ms, sessions))
                .await
                .map_err(|e| Error::internal(format!("admission pass: {e}")))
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
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use overlord_core::clock::FixedClock;
    use overlord_core::state::open_lock_file;
    use overlord_core::{Env, Error};

    use super::{
        AdmissionPass, COUNT_MS, DaemonPass, PassWork, ProcessLoop, SessionCount, ticket_open,
    };
    use crate::daemon::Loop;
    use crate::processes::files::{
        Request, is_admitted, is_cancelled, read_heartbeat, write_request,
    };
    use crate::processes::pool::Res;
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

    #[tokio::test(flavor = "current_thread")]
    async fn admission_lock_does_not_hold_the_database_or_block_tokio() {
        let dir = tempfile::tempdir().unwrap();
        let request = Request {
            session: None,
            at: 1.0,
            command: "true".into(),
            cwd: "/repo".into(),
            pid: std::process::id(),
            port: None,
            service: false,
            ticket: None,
            workspace: "/repo".into(),
            on_move: None,
            claim_dispatch: true,
        };
        write_request(dir.path(), "queued", &request).unwrap();
        write_request(
            dir.path(),
            "foreign",
            &Request {
                session: Some("absent".into()),
                ..request
            },
        )
        .unwrap();

        let work = Arc::new(PassWork {
            db: Mutex::new(overlord_db::testdb()),
            env: Env::empty()
                .with("HOME", dir.path().to_string_lossy())
                .with("OVERLORD_PROCESSES", "on"),
            capacity: Some(Res {
                cpu: 10_000,
                ram: 32_768,
            }),
            dir: dir.path().to_path_buf(),
            ranked_for: Box::new(|_, _| Vec::new()),
        });
        let mut pass = DaemonPass {
            work: Arc::clone(&work),
            clock: Arc::new(FixedClock::new(1.0)),
            rpc: Arc::new(FakeHost::down()),
            count: SessionCount::default(),
        };
        let admission_lock = open_lock_file(&dir.path().join("admission.lock")).unwrap();
        admission_lock.lock().unwrap();
        let (release, released) = mpsc::channel();
        // Always release the real lock, even if a regression prevents Tokio from scheduling the observer.
        let watchdog = std::thread::spawn(move || {
            let result = released.recv_timeout(Duration::from_secs(3));
            drop(admission_lock);
            result
        });

        let observer = tokio::spawn(async move {
            // The foreign cancel precedes admission in apply_plan: planning is finished when this appears.
            tokio::time::timeout(Duration::from_secs(2), async {
                while !is_cancelled(&work.dir, "foreign") {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
            let db_available = work.db.try_lock().is_ok();
            let admission_pending =
                !is_admitted(&work.dir, "queued") && read_heartbeat(&work.dir).is_none();
            release.send(()).unwrap();
            (db_available, admission_pending)
        });
        let result = pass.pass().await;
        let observed = observer.await;
        assert!(
            watchdog.join().unwrap().is_ok(),
            "Tokio could not observe application while the admission lock was held"
        );
        let (db_available, admission_pending) = observed.unwrap();
        assert!(db_available, "admission held the planning database guard");
        assert!(admission_pending, "admission ignored the file lock");
        result.unwrap();
        assert!(is_admitted(dir.path(), "queued"));
        assert!(read_heartbeat(dir.path()).unwrap().enabled);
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
