//! The loop runtime (`Daemon`, `Loop`, `Wake`) on a fake clock.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use crate::daemon::{Daemon, LOOP_GRACE, Loop, Wake};
use overlord_core::clock::FakeClock;
use tokio::sync::{Notify, oneshot};

/// Counts its passes; a pass waits on `gate` when one is set.
struct Counting {
    passes: Arc<AtomicUsize>,
    wake: Wake,
    gate: Option<Arc<Notify>>,
    done: Arc<AtomicBool>,
}

impl Loop for Counting {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(60)
    }
    fn wake(&self) -> Option<Wake> {
        Some(self.wake.clone())
    }
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            self.passes.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = &self.gate {
                gate.notified().await;
            }
            self.done.store(true, Ordering::SeqCst);
        })
    }
}

fn counting(gate: Option<Arc<Notify>>) -> (Counting, Arc<AtomicUsize>, Wake, Arc<AtomicBool>) {
    let (passes, wake, done) = (
        Arc::new(AtomicUsize::new(0)),
        Wake::new(),
        Arc::new(AtomicBool::new(false)),
    );
    let each = Counting {
        passes: Arc::clone(&passes),
        wake: wake.clone(),
        gate,
        done: Arc::clone(&done),
    };
    (each, passes, wake, done)
}

/// Let the spawned tasks run until `ready` holds (a current-thread runtime: yielding is what moves them).
async fn until(ready: impl Fn() -> bool) {
    for _ in 0..10_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
}

#[tokio::test]
async fn a_loop_passes_at_boot_then_each_interval_or_when_woken() {
    let clock = FakeClock::new(1_800_000_000.0);
    let (each, passes, wake, _) = counting(None);
    let mut daemon = Daemon::new(Arc::new(clock.clone()));
    daemon.add_loop(Box::new(each));
    let (shutdown, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(daemon.run(None, axum::Router::new(), async {
        let _ = stopped.await;
    }));
    until(|| passes.load(Ordering::SeqCst) == 1 && clock.sleepers() == 1).await;
    clock.advance(Duration::from_secs(59));
    tokio::task::yield_now().await;
    assert_eq!(passes.load(Ordering::SeqCst), 1);
    clock.advance(Duration::from_secs(1));
    until(|| passes.load(Ordering::SeqCst) == 2 && clock.sleepers() == 1).await;
    wake.wake();
    until(|| passes.load(Ordering::SeqCst) == 3).await;
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_lets_a_running_pass_end_first() {
    let gate = Arc::new(Notify::new());
    let (each, passes, _, done) = counting(Some(Arc::clone(&gate)));
    let mut daemon = Daemon::new(Arc::new(FakeClock::new(0.0)));
    daemon.add_loop(Box::new(each));
    let (shutdown, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(daemon.run(None, axum::Router::new(), async {
        let _ = stopped.await;
    }));
    until(|| passes.load(Ordering::SeqCst) == 1).await;
    shutdown.send(()).unwrap();
    tokio::task::yield_now().await;
    assert!(!running.is_finished());
    gate.notify_one();
    running.await.unwrap().unwrap();
    assert!(done.load(Ordering::SeqCst));
    assert_eq!(passes.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_pass_that_never_ends_holds_shutdown_only_for_the_grace() {
    let (each, passes, _, done) = counting(Some(Arc::new(Notify::new())));
    let mut daemon = Daemon::new(Arc::new(FakeClock::new(0.0)));
    daemon.add_loop(Box::new(each));
    let started = tokio::time::Instant::now();
    let (shutdown, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(daemon.run(None, axum::Router::new(), async {
        let _ = stopped.await;
    }));
    until(|| passes.load(Ordering::SeqCst) == 1).await;
    shutdown.send(()).unwrap();
    running.await.unwrap().unwrap();
    assert!(!done.load(Ordering::SeqCst));
    assert!(started.elapsed() >= LOOP_GRACE);
}

/// A loop whose pass panics.
struct Panicking;

impl Loop for Panicking {
    fn name(&self) -> &'static str {
        "panicking"
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(60)
    }
    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async { panic!("a bug in the pass") })
    }
}

#[tokio::test]
async fn a_loop_that_dies_before_the_stop_ends_the_daemon_with_an_error_naming_it() {
    let mut daemon = Daemon::new(Arc::new(FakeClock::new(0.0)));
    daemon.add_loop(Box::new(Panicking));
    let ran = tokio::time::timeout(
        Duration::from_secs(10),
        daemon.run(None, axum::Router::new(), std::future::pending()),
    )
    .await
    .expect("a daemon whose loop died ends, so its supervisor starts it again");
    let why = ran.unwrap_err();
    assert!(why.message().contains("a loop failed"), "{}", why.message());
}
