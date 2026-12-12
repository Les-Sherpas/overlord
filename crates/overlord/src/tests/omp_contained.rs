//! The supervisor starts every session on omp, contained in Overlord's own directories; a start whose omp cannot be
//! set up or cannot be found fails, saying why, and backs off. `OVERLORD_OMP` points at `fake-agent`, which records
//! its argv and the variables an omp launch sets.

use crate::tests::rpc_support as support;

use std::path::Path;

use overlord_core::FakeClock;
use serde_json::Value;
use support::{Fake, Logs, SESSION, T0, recorded, spec, supervisor};

/// A world whose omp is the fake agent, in a root of its own, with the variables omp must be kept clear of.
fn world() -> Fake {
    let fake = Fake::new();
    let root = fake.root().join("root");
    fake.with("OVERLORD_ROOT", root.to_string_lossy())
        .with("OMPCODE", "1")
        .with("OMP_PROFILE", "work")
}

/// What the fake recorded on its start: its argv and the launch variables it saw.
fn starts(fake: &Fake) -> Vec<Value> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["argv"].is_array())
        .collect()
}

fn argv_of(start: &Value) -> Vec<&str> {
    start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect()
}

async fn start_one(fake: &Fake) -> (Vec<Value>, Logs) {
    let (sup, logs, _) = supervisor(fake, &FakeClock::new(T0), |_| {});
    sup.start(&spec(fake)).await.unwrap();
    sup.stop(SESSION).await.unwrap();
    (starts(fake), logs)
}

#[tokio::test]
async fn an_omp_child_is_contained_in_overlords_directories_and_loads_its_extensions() {
    let fake = world();
    let (started, logs) = start_one(&fake).await;
    let [start] = started.as_slice() else {
        panic!("one start expected: {started:?}");
    };
    let root = fake.root().join("root/omp");
    let argv = argv_of(start);
    assert_eq!(
        argv[..2],
        ["--config", root.join("config.yml").to_str().unwrap()]
    );
    let flags: Vec<&str> = argv[2..]
        .iter()
        .copied()
        .take_while(|w| *w != "--mode")
        .collect();
    assert_eq!(flags.len(), 10, "{argv:?}");
    for pair in flags.chunks(2) {
        assert_eq!(pair[0], "-e");
        assert!(
            Path::new(pair[1]).starts_with(root.join("extensions")),
            "{}",
            pair[1]
        );
        assert!(Path::new(pair[1]).is_file(), "{}", pair[1]);
    }
    let seen = &start["env"];
    assert_eq!(
        seen["PI_CODING_AGENT_DIR"],
        fake.root().join("agent").to_str().unwrap()
    );
    assert_eq!(
        seen["OMP_DAEMON_DIR"],
        root.join("root/run/daemon").to_str().unwrap()
    );
    assert_eq!(seen["OVERLORD_EXE"], support::FAKE_OMP);
    assert_eq!(seen["OMPCODE"], Value::Null);
    assert_eq!(seen["OMP_PROFILE"], Value::Null);
    let mcp: Value =
        serde_json::from_str(&std::fs::read_to_string(fake.root().join("agent/mcp.json")).unwrap())
            .unwrap();
    assert_eq!(mcp["mcpServers"]["overlord"], crate::omp::managed_entry());
    assert!(
        logs.has(&format!("rpc: {SESSION} ready")),
        "{:?}",
        logs.lines()
    );
}

#[tokio::test]
async fn a_missing_omp_fails_the_start_naming_the_program_and_backs_off() {
    let fake = world();
    let missing = fake.root().join("missing-omp");
    let fake = fake.with("OVERLORD_OMP", missing.to_string_lossy());
    let (sup, logs, _) = supervisor(&fake, &FakeClock::new(T0), |_| {});
    let err = sup.start(&spec(&fake)).await.unwrap_err().to_string();
    let why = format!("omp could not start ({})", missing.display());
    assert!(err.contains(&why), "{err}");
    assert!(
        logs.lines().iter().any(|l| {
            l.starts_with(&format!("rpc: {SESSION} {why}: ")) && l.contains(", restarting in ")
        }),
        "{:?}",
        logs.lines()
    );
    assert_eq!(starts(&fake), Vec::<Value>::new());
}

#[tokio::test]
async fn a_broken_mcp_json_fails_the_start_naming_it_and_is_left_alone() {
    let fake = world();
    let mcp = fake.root().join("agent/mcp.json");
    std::fs::write(&mcp, "{not json").unwrap();
    let (sup, logs, _) = supervisor(&fake, &FakeClock::new(T0), |_| {});
    let err = sup.start(&spec(&fake)).await.unwrap_err().to_string();
    assert!(
        err.contains("omp's setup") && err.contains("mcp.json"),
        "{err}"
    );
    assert!(
        logs.lines().iter().any(|l| {
            l.starts_with(&format!("rpc: {SESSION} omp's setup: "))
                && l.contains("mcp.json")
                && l.contains(", restarting in ")
        }),
        "{:?}",
        logs.lines()
    );
    assert_eq!(starts(&fake), Vec::<Value>::new());
    assert_eq!(std::fs::read_to_string(&mcp).unwrap(), "{not json");
}

#[tokio::test]
async fn an_omp_child_slow_to_list_its_commands_does_not_hold_the_start_reply() {
    // The extensions diagnostic asks `get_available_commands`; this child never answers it (the command timeout is
    // 30 s), yet the start must return.
    let fake = world().with("FAKE_AGENT_HANG_COMMANDS", "1");
    let (sup, logs, _) = supervisor(&fake, &FakeClock::new(T0), |_| {});
    tokio::time::timeout(std::time::Duration::from_secs(10), sup.start(&spec(&fake)))
        .await
        .expect("start waited on the extensions diagnostic")
        .unwrap();
    assert!(
        logs.has(&format!("rpc: {SESSION} ready")),
        "{:?}",
        logs.lines()
    );
    sup.stop(SESSION).await.unwrap();
}
