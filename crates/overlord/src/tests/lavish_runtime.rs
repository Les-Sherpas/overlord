//! The lavish runtime: start on demand, one start at a time, the ready check, the exit accounting and the shutdown
//! ladder, against a fake lavish.

use crate::tests::api_support;
use crate::tests::lavish_support;

use std::sync::Arc;
use std::time::Duration;

use crate::lavish::runtime::{Accounting, Lavish, Sig, SpawnSpec, Spawner, Timing};
use crate::lavish::status::{self, Status};
use lavish_support::{FakeSpawner, Install, Mode, fake_port, install, listening};
use overlord_core::FakeClock;

const T0: f64 = 1_800_000_000.0;

fn quick() -> Timing {
    Timing {
        ready_within: Duration::from_millis(600),
        ready_poll: Duration::from_millis(20),
        term_after: Duration::from_millis(150),
        kill_after: Duration::from_millis(400),
    }
}

fn lavish(it: &Install, spawner: &Arc<FakeSpawner>, clock: &FakeClock) -> Lavish {
    Lavish::with(
        &it.env,
        Arc::new(clock.clone()),
        it.exec.clone(),
        spawner.clone(),
        quick(),
    )
}

#[tokio::test]
async fn the_first_need_starts_one_server_with_the_pinned_environment_and_the_next_reuses_it() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    assert_eq!(lavish.running(), None);
    let (a, b) = tokio::join!(lavish.ensure(), lavish.ensure());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a, b);
    assert_eq!(spawner.starts(), 1, "two callers, one start");
    assert_eq!(lavish.ensure().await.unwrap(), a);
    assert_eq!(spawner.starts(), 1);
    assert_eq!(lavish.running(), Some(a.clone()));
    let spec = spawner.specs.lock().unwrap()[0].clone();
    // The node `doctor --host` finds, here the runtime's own, and exactly the server's variables.
    assert_eq!(spec.program, it.world.root().join("overlord-root/bin/node"));
    assert_eq!(spec.args[1..], ["server", "--port", &a.port.to_string()]);
    let names: Vec<&str> = spec.env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        names,
        [
            "LAVISH_AXI_STATE_DIR",
            "LAVISH_AXI_NO_OPEN",
            "LAVISH_AXI_TELEMETRY",
            "HOME",
            "PATH",
            "LAVISH_AXI_HOST"
        ]
    );
    let host = spec
        .env
        .iter()
        .find(|(k, _)| k == "LAVISH_AXI_HOST")
        .unwrap();
    assert_eq!(host.1, "127.0.0.1");
    lavish.shutdown().await;
}

#[tokio::test]
async fn a_server_that_is_the_wrong_version_or_listens_beyond_loopback_is_killed_and_refused() {
    for (mode, says) in [
        (Mode::WrongVersion, "9.9.9"),
        (Mode::BeyondLoopback, "127.0.0.1 alone"),
    ] {
        let it = install();
        let spawner = FakeSpawner::new(&it.env, mode);
        let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
        let refused = lavish.ensure().await.unwrap_err().to_string();
        assert!(refused.contains(says), "{refused}");
        assert_eq!(*spawner.signals.lock().unwrap(), [Sig::Kill]);
        assert_eq!(lavish.running(), None);
    }
}

#[tokio::test]
async fn a_runtime_at_another_version_starts_that_versions_cli_and_waits_for_that_version() {
    let it = install();
    let cli = it
        .world
        .root()
        .join("overlord-root/tools/lavish-axi-9.9.9/node_modules/lavish-axi/dist/cli.mjs");
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "").unwrap();
    // In this mode the fake answers 9.9.9, as a lavish-axi 9.9.9 would.
    let spawner = FakeSpawner::new(&it.env, Mode::WrongVersion);
    let at = lavish(&it, &spawner, &FakeClock::new(T0)).at_version("9.9.9");
    let endpoint = at.ensure().await.unwrap();
    assert_eq!(
        spawner.specs.lock().unwrap()[0].args[0],
        cli.to_string_lossy()
    );
    assert_eq!(at.running(), Some(endpoint));
    at.shutdown().await;
    // The pinned runtime refuses the very same server.
    let refused = lavish(&it, &spawner, &FakeClock::new(T0))
        .ensure()
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("9.9.9") && refused.contains("0.1.100"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_server_that_exits_before_it_is_ready_or_never_answers_fails_the_start_with_what_it_said()
{
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::ExitsAtOnce);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(
        refused.contains("exited") && refused.contains("boom"),
        "{refused}"
    );
    spawner.set(Mode::Silent);
    let started = std::time::Instant::now();
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(refused.contains("not ready"), "{refused}");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(*spawner.signals.lock().unwrap(), [Sig::Kill]);
}

#[tokio::test]
async fn three_exits_within_a_minute_of_their_starts_refuse_the_next_start_for_five_minutes() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::ExitsAtOnce);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    for _ in 0..3 {
        lavish.ensure().await.unwrap_err();
        clock.advance(Duration::from_secs(5));
    }
    assert_eq!(spawner.starts(), 3);
    assert!(
        status::line(&it.env, T0 + 15.0)
            .starts_with("failing: exited 3 times within 60 s of starting"),
        "{}",
        status::line(&it.env, T0 + 15.0)
    );
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(
        refused.contains("keeps exiting") && refused.contains("boom"),
        "{refused}"
    );
    assert_eq!(spawner.starts(), 3, "refused without a start");
    clock.advance(Duration::from_secs(301));
    spawner.set(Mode::Healthy);
    lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 4);
    lavish.shutdown().await;
}

#[test]
fn accounting_counts_only_exits_within_a_minute_and_a_long_run_forgives_the_earlier_ones() {
    let mut a = Accounting::default();
    assert_eq!(a.exited(0.0, 10.0), None);
    assert_eq!(a.exited(20.0, 30.0), None);
    assert_eq!(
        a.exited(100.0, 200.0),
        None,
        "a long run is no failure and clears the count"
    );
    assert_eq!(a.exited(300.0, 310.0), None);
    assert_eq!(a.exited(320.0, 330.0), None);
    assert_eq!(a.exited(340.0, 350.0), Some(650.0));
    assert_eq!(a.refused(400.0), Some(650.0));
    assert_eq!(a.refused(651.0), None);
}

#[tokio::test]
async fn clean_exits_soon_after_their_starts_are_lavishs_own_and_never_refuse_a_start() {
    // Lavish exits with code 0 a second after its last session ended: a publish, an end and so on, three times in a
    // minute, is no failure.
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    for _ in 0..3 {
        lavish.ensure().await.unwrap();
        clock.advance(Duration::from_secs(5));
        spawner.stop_all();
        for _ in 0..100 {
            if lavish.running().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(lavish.running(), None);
    }
    lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 4);
    assert!(
        matches!(status::read(&it.env), Some(Status::Running { .. })),
        "no failing status was written"
    );
    lavish.shutdown().await;
}

#[tokio::test]
async fn an_idle_exit_is_not_a_failure_the_next_need_starts_a_new_server() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    let first = lavish.ensure().await.unwrap();
    clock.advance(Duration::from_mins(30));
    spawner.stop_all();
    for _ in 0..100 {
        if lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(lavish.running(), None);
    let second = lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 2);
    assert_ne!(first.port, 0);
    assert_ne!(second.port, 0);
    lavish.shutdown().await;
}

#[tokio::test]
async fn shutdown_asks_then_terms_then_kills() {
    let it = install();
    for (mode, want) in [
        (Mode::Healthy, vec![]),
        (Mode::IgnoresShutdown, vec![Sig::Term]),
        (Mode::Stubborn, vec![Sig::Term, Sig::Kill]),
    ] {
        let spawner = FakeSpawner::new(&it.env, mode);
        let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
        lavish.ensure().await.unwrap();
        lavish.shutdown().await;
        assert_eq!(
            spawner.shutdowns.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "{mode:?}"
        );
        assert_eq!(*spawner.signals.lock().unwrap(), want, "{mode:?}");
        assert_eq!(lavish.running(), None, "{mode:?}");
        // A server that was stopped on purpose is not a failed one.
        assert_eq!(status::read(&it.env), None);
    }
}

#[tokio::test]
async fn the_status_file_names_the_running_server_and_goes_when_it_does() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
    let endpoint = lavish.ensure().await.unwrap();
    match status::read(&it.env) {
        Some(Status::Running {
            version, port, pid, ..
        }) => {
            assert_eq!(
                (version.as_str(), port, pid),
                ("0.1.100", endpoint.port, 4242)
            );
        }
        other => panic!("{other:?}"),
    }
    lavish.shutdown().await;
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
}

#[tokio::test]
async fn an_orphan_a_dead_overlordd_left_on_the_state_dir_is_stopped_before_a_new_server_starts() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    // The orphan: a server on the same state dir that a status file still names.
    let tools = crate::lavish::tools::Tools::of(&it.env, it.exec.as_ref()).unwrap();
    let port = fake_port();
    spawner
        .spawn(&SpawnSpec {
            program: tools.node.clone(),
            args: tools.server_args(port),
            env: tools.server_env(),
        })
        .unwrap();
    status::write(
        &it.env,
        &Status::Running {
            version: "0.1.100".into(),
            port,
            pid: 1,
            started_ts: T0,
        },
    )
    .unwrap();
    let endpoint = lavish.ensure().await.unwrap();
    assert_eq!(
        spawner.shutdowns.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_ne!(endpoint.port, port);
    lavish.shutdown().await;
}

#[test]
fn an_api_deps_holds_a_lavish_that_has_started_nothing() {
    let fixture = api_support::Fixture::new();
    assert_eq!(fixture.deps().lavish.running(), None);
}

#[tokio::test]
async fn a_start_in_progress_at_shutdown_is_stopped_with_it_and_no_start_follows() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::Healthy);
    spawner
        .slow_start
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let lavish = Arc::new(lavish(&it, &spawner, &FakeClock::new(T0)));
    let starting = tokio::spawn({
        let lavish = Arc::clone(&lavish);
        async move { lavish.ensure().await }
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while spawner.starts() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the start never began"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(spawner.starts(), 1, "the start is under way");
    assert_eq!(lavish.running(), None, "and not ready yet");
    lavish.shutdown().await;
    let started = starting.await.unwrap().unwrap();
    assert_eq!(
        lavish.running(),
        None,
        "the server the start made is stopped"
    );
    assert!(
        !listening(&it.env, started.port).await,
        "the child still listens"
    );
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(refused.contains("overlordd is stopping"), "{refused}");
    assert_eq!(spawner.starts(), 1);
}

#[tokio::test]
async fn a_server_an_older_overlordd_left_at_another_version_is_stopped_too() {
    let it = install();
    let spawner = FakeSpawner::new(&it.env, Mode::WrongVersion);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    let tools = crate::lavish::tools::Tools::of(&it.env, it.exec.as_ref()).unwrap();
    let port = fake_port();
    spawner
        .spawn(&SpawnSpec {
            program: tools.node.clone(),
            args: tools.server_args(port),
            env: tools.server_env(),
        })
        .unwrap();
    status::write(
        &it.env,
        &Status::Running {
            version: "9.9.9".into(),
            port,
            pid: 1,
            started_ts: T0,
        },
    )
    .unwrap();
    spawner.set(Mode::Healthy);
    let endpoint = lavish.ensure().await.unwrap();
    assert_eq!(
        spawner.shutdowns.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_ne!(endpoint.port, port);
    lavish.shutdown().await;
}

#[tokio::test]
async fn a_handoff_lock_is_dropped_once_nobody_holds_or_waits_on_it() {
    let it = install();
    let lavish = Arc::new(lavish(
        &it,
        &FakeSpawner::new(&it.env, Mode::Healthy),
        &FakeClock::new(T0),
    ));
    let first = lavish.handoff("k1").await;
    let other = lavish.handoff("k2").await;
    let waiting = tokio::spawn({
        let lavish = Arc::clone(&lavish);
        async move { lavish.handoff("k1").await }
    });
    tokio::task::yield_now().await;
    assert_eq!(lavish.handoff_keys(), 2);
    drop(first);
    assert_eq!(lavish.handoff_keys(), 2, "a waiter still wants k1");
    drop(other);
    assert_eq!(lavish.handoff_keys(), 1);
    drop(waiting.await.unwrap());
    assert_eq!(lavish.handoff_keys(), 0);
    // A waiter that gives up leaves nothing behind either.
    let held = lavish.handoff("k3").await;
    let gave_up = tokio::time::timeout(Duration::from_millis(50), lavish.handoff("k3")).await;
    assert!(gave_up.is_err());
    drop(held);
    assert_eq!(lavish.handoff_keys(), 0);
}
