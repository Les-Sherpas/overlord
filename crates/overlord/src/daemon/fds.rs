//! overlordd's open files. launchd starts a `LaunchAgent` with a soft limit of 256, and overlordd holds about four per
//! session (its child's pipes, its MCP socket) on top of its db handles: past ~50 sessions every open fails with
//! « Too many open files (os error 24) », the db's included. [`raise_limit`] lifts the soft limit at the daemon's start,
//! whatever job or script launched it; [`FdWatchLoop`] logs an error and raises a host alert on every panel while the
//! open files pass [`CROWDED_PERCENT`] of it.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::{Clock, Error};
use overlord_db::Db;
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

use super::Loop;
use crate::store::host_alerts;

/// The soft limits [`raise_limit`] tries, in order, each capped by the hard limit. macOS refuses (EINVAL) a soft limit
/// above `kern.maxfilesperproc`, which is 10240 or more.
const WANTED: [u64; 2] = [65_536, 10_240];

/// The share of the soft limit past which the open files are an alert.
pub const CROWDED_PERCENT: u64 = 80;

/// The host alert's key, on every workspace's panel.
pub const ALERT_KEY: &str = "overlordd-open-files";

const WATCH_EVERY: Duration = Duration::from_secs(30);

/// A few missed passes: a daemon that died crowded does not leave its alert up.
const ALERT_TTL_SECONDS: u32 = 120;

/// Lift this process's soft open-files limit to the first of [`WANTED`] the system takes; never lowers it. Answers the
/// soft limit before and after, `None` for unlimited.
pub fn raise_limit() -> (Option<u64>, Option<u64>) {
    let Rlimit { current, maximum } = getrlimit(Resource::Nofile);
    for wanted in WANTED {
        let wanted = maximum.map_or(wanted, |hard| wanted.min(hard));
        if current.is_none_or(|soft| soft >= wanted) {
            break;
        }
        let raised = Rlimit {
            current: Some(wanted),
            maximum,
        };
        if setrlimit(Resource::Nofile, raised).is_ok() {
            break;
        }
    }
    (current, getrlimit(Resource::Nofile).current)
}

/// The files this process holds open (`/dev/fd`, less the one listing it).
pub fn open_count() -> std::io::Result<usize> {
    Ok(std::fs::read_dir("/dev/fd")?.count().saturating_sub(1))
}

/// Whether `open` files are past [`CROWDED_PERCENT`] of the soft `limit`; never under no limit.
fn crowded(open: usize, limit: Option<u64>) -> bool {
    limit.is_some_and(|limit| {
        u64::try_from(open).unwrap_or(u64::MAX).saturating_mul(100)
            >= limit.saturating_mul(CROWDED_PERCENT)
    })
}

/// A pass every [`WATCH_EVERY`]: the open files against the soft limit, on its own db handle (held, so the alert still
/// writes when no file can open).
pub struct FdWatchLoop {
    db: Db,
    clock: Arc<dyn Clock>,
    alerted: bool,
}

impl std::fmt::Debug for FdWatchLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FdWatchLoop")
            .field("alerted", &self.alerted)
            .finish_non_exhaustive()
    }
}

impl FdWatchLoop {
    pub fn new(db: Db, clock: Arc<dyn Clock>) -> FdWatchLoop {
        FdWatchLoop {
            db,
            clock,
            alerted: false,
        }
    }

    /// Raise or renew the alert while `open` is crowded under `limit`, with an error line; clear it once it is not.
    pub fn observe(&mut self, open: usize, limit: Option<u64>) -> Result<(), Error> {
        if let Some(limit) = limit.filter(|_| crowded(open, limit)) {
            tracing::error!(
                "overlordd: {open} files open of a limit of {limit}: at the limit every verb fails with \
                 « Too many open files (os error 24) »"
            );
            let what = format!("overlordd holds {open} open files of its limit of {limit}");
            let why = "At the limit every verb and the panel fail with « Too many open files ». Close idle sessions, \
                       or restart overlord's core job, which raises the limit at its start.";
            host_alerts::put(
                &self.db,
                ALERT_KEY,
                &what,
                why,
                Some(ALERT_TTL_SECONDS),
                self.clock.now(),
            )?;
            self.alerted = true;
        } else if self.alerted {
            host_alerts::clear(&self.db, ALERT_KEY)?;
            self.alerted = false;
        }
        Ok(())
    }

    fn once(&mut self) -> Result<(), Error> {
        let limit = getrlimit(Resource::Nofile).current;
        let open = match open_count() {
            Ok(open) => open,
            // No file left to list them with: the limit itself.
            Err(e) if e.raw_os_error() == Some(rustix::io::Errno::MFILE.raw_os_error()) => {
                limit.map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX))
            }
            Err(e) => return Err(Error::io(std::path::Path::new("/dev/fd"), &e)),
        };
        self.observe(open, limit)
    }
}

impl Loop for FdWatchLoop {
    fn name(&self) -> &'static str {
        "open files"
    }

    fn interval(&self) -> Duration {
        WATCH_EVERY
    }

    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            if let Err(e) = self.once() {
                tracing::info!("overlordd: open files: {}", e.message());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use overlord_core::clock::FixedClock;
    use overlord_db::testdb;

    use super::*;

    const T0: f64 = 1_800_000_000.0;

    fn watch() -> FdWatchLoop {
        FdWatchLoop::new(testdb(), Arc::new(FixedClock::new(T0)))
    }

    fn alerts(w: &FdWatchLoop) -> Vec<String> {
        host_alerts::live(&w.db, T0)
            .unwrap()
            .into_iter()
            .map(|a| a.key)
            .collect()
    }

    #[test]
    fn crowded_from_eighty_percent_of_the_limit_and_never_without_one() {
        assert!(!crowded(799, Some(1000)));
        assert!(crowded(800, Some(1000)));
        assert!(crowded(usize::MAX, Some(u64::MAX)));
        assert!(!crowded(usize::MAX, None));
    }

    #[test]
    fn the_alert_is_up_while_crowded_and_cleared_once_not() {
        let mut w = watch();
        w.observe(100, Some(256)).unwrap();
        assert_eq!(alerts(&w), Vec::<String>::new());
        w.observe(230, Some(256)).unwrap();
        assert_eq!(alerts(&w), [ALERT_KEY]);
        let alert = host_alerts::live(&w.db, T0).unwrap().remove(0);
        assert!(
            alert.what.contains("230") && alert.what.contains("256"),
            "{}",
            alert.what
        );
        assert_eq!(alert.expires, Some(T0 + f64::from(ALERT_TTL_SECONDS)));
        w.observe(100, Some(256)).unwrap();
        assert_eq!(alerts(&w), Vec::<String>::new());
    }

    #[test]
    fn raising_the_limit_never_lowers_it_and_reaches_ten_thousand_files_where_the_hard_limit_allows()
     {
        let hard = getrlimit(Resource::Nofile).maximum;
        let (before, after) = raise_limit();
        let floor = hard.map_or(10_240, |h| h.min(10_240));
        assert!(after.is_none_or(|a| a >= floor), "{after:?} under {floor}");
        assert!(before.is_none_or(|b| after.is_none_or(|a| a >= b)));
    }

    #[test]
    fn opened_files_are_counted() {
        // At least: tests running in parallel in this process open and close files of their own.
        let before = open_count().unwrap();
        let files: Vec<std::fs::File> = (0..20).map(|_| tempfile::tempfile().unwrap()).collect();
        assert!(open_count().unwrap() >= before + files.len() - 5);
    }
}
