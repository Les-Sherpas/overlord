#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use overlord_core::clock::FakeClock;
use overlord_node_proto::{IrcBody, IrcResultBody, MeshPeer};

use super::fake_daemon::{FakeDaemon, FakeSession};
use super::{IrcFuture, IrcRoute, MeshBridge, PROXY_PID_FLOOR, local_peers, proxy_pid};
use crate::mesh::{Mesh, MeshPeerFacts, TITLE};

fn peer(name: &str) -> MeshPeer {
    MeshPeer {
        name: name.to_owned(),
        cwd: format!("/work/{name}"),
        status: "idle".to_owned(),
    }
}

fn facts(title: Option<&str>) -> MeshPeerFacts {
    MeshPeerFacts {
        title: title.map(str::to_owned),
        cwd: "/w".to_owned(),
        status: "running".to_owned(),
        running: 0,
    }
}

#[test]
fn a_proxy_pid_is_stable_above_every_real_pid_and_skips_a_taken_one() {
    let first = proxy_pid("FizzyMeitner", |_| false);
    assert!(first >= PROXY_PID_FLOOR);
    assert_eq!(proxy_pid("FizzyMeitner", |_| false), first);
    assert_ne!(proxy_pid("JollyFeynman", |_| false), first);
    let next = proxy_pid("FizzyMeitner", |pid| pid == first);
    assert!(next >= PROXY_PID_FLOOR);
    assert_ne!(next, first);
}

#[test]
fn local_peers_are_the_titled_sessions_less_overlordd_and_the_proxies() {
    let own = 4242;
    let peers = HashMap::from([
        (10, facts(Some("Bob"))),
        (11, facts(Some("Alice"))),
        (12, facts(Some("Alice"))),
        (13, facts(None)),
        (own, facts(Some("anything"))),
        (14, facts(Some(TITLE))),
        (PROXY_PID_FLOOR + 3, facts(Some("Remote"))),
    ]);
    let local = local_peers(&peers, own);
    let names: Vec<(u32, &str)> = local
        .iter()
        .map(|(pid, p)| (*pid, p.name.as_str()))
        .collect();
    assert_eq!(names, [(11, "Alice"), (10, "Bob")]);
}

/// A route that records each `irc` and answers it `injected`.
#[derive(Debug, Default)]
struct Recorded(Mutex<Vec<IrcBody>>);

impl IrcRoute for Recorded {
    fn carry(&self, irc: IrcBody) -> IrcFuture<'_> {
        Box::pin(async move {
            let request = irc.request.clone();
            self.0.lock().unwrap().push(irc);
            IrcResultBody {
                request,
                outcome: "injected".to_owned(),
                error: None,
            }
        })
    }
}

fn bridge_on(dir: &Path) -> Arc<MeshBridge> {
    let clock = Arc::new(FakeClock::new(1_000.0));
    let mesh = Arc::new(Mesh::new(dir.to_path_buf(), dir, clock.clone()));
    MeshBridge::new(mesh, clock)
}

async fn until(what: &str, mut cond: impl AsyncFnMut() -> bool) {
    for _ in 0..500 {
        if cond().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

#[tokio::test]
async fn a_session_writes_to_a_remote_session_s_proxy_and_reads_its_answer_from_it() {
    let daemon = FakeDaemon::start();
    let bridge = bridge_on(&daemon.dir);
    let route = Arc::new(Recorded::default());
    bridge.set_route(Arc::<Recorded>::clone(&route));
    let alice = FakeSession::join(&daemon.dir, 100, "Alice", "/work/alice").await;
    bridge.publish(vec![peer("Bob")]).await;
    until("Alice sees Bob", async || alice.pid_of("Bob").is_some()).await;
    let bob = alice.pid_of("Bob").unwrap();
    assert_eq!(bridge.proxy_of("Bob").await, Some(bob));
    assert!(bob >= PROXY_PID_FLOOR);

    let receipt = alice.write(bob, "QUESTION: retries?").await;
    assert_eq!(receipt["outcome"], "injected");
    let carried = route.0.lock().unwrap().clone();
    assert_eq!(carried.len(), 1);
    assert_eq!(
        (
            carried[0].from.as_str(),
            carried[0].to.as_str(),
            carried[0].body.as_str()
        ),
        ("Alice", "Bob", "QUESTION: retries?")
    );
    assert_eq!(
        (carried[0].from_agent.as_str(), carried[0].to_agent.as_str()),
        ("Main", "Main")
    );

    let answer = bridge
        .deliver(IrcBody {
            request: "r1".to_owned(),
            from: "Bob".to_owned(),
            from_agent: "Main".to_owned(),
            to: "Alice".to_owned(),
            to_agent: "Main".to_owned(),
            body: "3".to_owned(),
            progress: false,
        })
        .await;
    assert_eq!(
        (answer.request.as_str(), answer.outcome.as_str()),
        ("r1", "injected")
    );
    let got = alice.received().await;
    assert_eq!(
        (got.from_label.as_str(), got.from_pid, got.body.as_str()),
        ("Bob", bob, "3")
    );
}

#[tokio::test]
async fn a_message_for_a_session_not_on_this_host_s_mesh_fails_naming_it_a_proxy_included() {
    let daemon = FakeDaemon::start();
    let bridge = bridge_on(&daemon.dir);
    let route = Arc::new(Recorded::default());
    bridge.set_route(Arc::<Recorded>::clone(&route));
    let missed = bridge
        .deliver(IrcBody {
            request: "r2".to_owned(),
            from: "Bob".to_owned(),
            from_agent: "Main".to_owned(),
            to: "Nobody".to_owned(),
            to_agent: "Main".to_owned(),
            body: "hi".to_owned(),
            progress: false,
        })
        .await;
    assert_eq!(missed.outcome, "failed");
    assert!(missed.error.unwrap().contains("Nobody"));

    // Carol runs elsewhere: her proxy here is no session of this host's to deliver to.
    bridge.publish(vec![peer("Bob"), peer("Carol")]).await;
    let alice = FakeSession::join(&daemon.dir, 100, "Alice", "/work/alice").await;
    until("Alice sees Bob and Carol", async || {
        alice.pid_of("Bob").is_some() && alice.pid_of("Carol").is_some()
    })
    .await;
    let looped = bridge
        .deliver(IrcBody {
            request: "r3".to_owned(),
            from: "Bob".to_owned(),
            from_agent: "Main".to_owned(),
            to: "Carol".to_owned(),
            to_agent: "Main".to_owned(),
            body: "hi".to_owned(),
            progress: false,
        })
        .await;
    assert_eq!(looped.outcome, "failed");
    assert!(route.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_proxy_the_route_no_longer_names_leaves_and_one_the_daemon_dropped_joins_again() {
    let daemon = FakeDaemon::start();
    let bridge = bridge_on(&daemon.dir);
    let alice = FakeSession::join(&daemon.dir, 100, "Alice", "/work/alice").await;
    bridge.publish(vec![peer("Bob")]).await;
    until("Alice sees Bob", async || alice.pid_of("Bob").is_some()).await;
    bridge.publish(Vec::new()).await;
    until("Bob left", async || alice.pid_of("Bob").is_none()).await;

    bridge.publish(vec![peer("Bob")]).await;
    until("Bob is back", async || alice.pid_of("Bob").is_some()).await;
    // A second join as Bob's pid closes the bridge's, as the daemon does with any pid joined twice.
    let bob = alice.pid_of("Bob").unwrap();
    let impostor = FakeSession::join(&daemon.dir, bob, "Impostor", "/x").await;
    drop(impostor);
    until("Bob's join dropped", async || alice.pid_of("Bob").is_none()).await;
    bridge.reconcile().await;
    until("Bob joined again", async || {
        alice.pid_of("Bob") == Some(bob)
    })
    .await;
}
