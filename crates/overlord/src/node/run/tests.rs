#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The node's loop on the fake session host (`rpc::fake`): a frame slow to run holds neither the poll nor the stop.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_core::exec::FakeExec;
use overlord_node_proto::session::SpawnSpec;
use overlord_node_proto::{Body, EventBody, Frame, FrameId, NodeId, SpawnBody};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::{FrameSource, POLL_EVERY, serve};
use crate::node::session::{NodeSessions, NodeSessionsConfig, Outgoing};
use crate::node::uplink::OutboxFull;
use crate::rpc::fake::{FakeHost, FakeRpc};

impl FrameSource for UnboundedReceiver<Frame> {
    fn next_frame(&mut self) -> impl Future<Output = Option<Frame>> + Send {
        self.recv()
    }
}

/// What the node sent the central, in order.
#[derive(Debug, Default)]
struct Sent(Mutex<Vec<Body>>);

impl Outgoing for Sent {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        let mut sent = self.0.lock().unwrap();
        sent.push(body);
        Ok(u64::try_from(sent.len()).unwrap())
    }
}

impl Sent {
    /// The sessions the node sent an event of.
    fn sessions(&self) -> Vec<String> {
        let mut sessions: Vec<String> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|body| match body {
                Body::Event(EventBody { session, .. }) => Some(session.clone()),
                _ => None,
            })
            .collect();
        sessions.dedup();
        sessions
    }
}

async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if ready() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("never ready");
}

fn spawn_frame(session: &str) -> Frame {
    let mut spec = SpawnSpec::blank(session);
    spec.model = Some("m".to_owned());
    Frame::new(
        FrameId("c1".to_owned()),
        1,
        NodeId("nd_laptop".to_owned()),
        Body::Spawn(SpawnBody {
            replica: format!("folders/{}", session.to_lowercase()),
            ticket: None,
            spec,
        }),
    )
}

#[tokio::test]
async fn a_stop_during_a_spawn_that_never_starts_ends_the_node_at_once_and_the_poll_runs_meanwhile()
{
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().hang_start = true;
    // B: a session the node's host resumed at its start, which the poll reports.
    rpc.lock().unwrap().child("B");
    let clock = FakeClock::new(1_000.0);
    let home = tempfile::tempdir().unwrap();
    let sent = Arc::new(Sent::default());
    let node = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::clone(&rpc))),
            home: home.path().to_owned(),
            central: "https://central.test".to_owned(),
            uplink: Arc::<Sent>::clone(&sent),
            clock: Arc::new(clock.clone()),
            exec: Arc::new(FakeExec::new()),
            snapshots: home.path().join("snapshots"),
            sessions_root: home.path().join("sessions"),
            local: crate::node::local_approval::NodeLocal::with(
                std::sync::Arc::new(crate::node::local_approval::NoConfirm),
                &std::env::temp_dir(),
            ),
            vault: None,
            follow: None,
            mesh_relay: None,
        },
        &Env::empty(),
    );
    let (frames, frames_rx) = unbounded_channel();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = {
        let clock = clock.clone();
        tokio::spawn(async move {
            serve(
                node,
                frames_rx,
                async {
                    let _ = stopped.await;
                },
                &clock,
            )
            .await;
        })
    };

    frames.send(spawn_frame("A")).unwrap();
    until(|| rpc.lock().unwrap().calls.iter().any(|c| c == "start A")).await;
    let reads = rpc.lock().unwrap().status_reads;
    until(|| clock.sleepers() > 0).await;
    clock.advance(POLL_EVERY);
    until(|| rpc.lock().unwrap().status_reads > reads).await;
    until(|| sent.sessions() == ["B"]).await;
    assert_eq!(
        sent.sessions(),
        ["B"],
        "the poll reported B while A's spawn runs, and left A to its spawn"
    );

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .expect("SIGTERM during a spawn that never ends: the node stops at once")
        .unwrap();
}

#[test]
fn a_node_whose_hub_is_not_up_yet_asks_again_within_seconds_not_after_five_minutes() {
    use crate::mimic::sync::{Outcome, SYNC_EVERY};
    let kept = Outcome::Kept("Mimic unreachable".into());
    let waits: Vec<u64> = (1..=10)
        .map(|n| super::models_wait(&kept, n).as_secs())
        .collect();
    assert_eq!(waits, [2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
    assert_eq!(super::models_wait(&Outcome::Written(3), 0), SYNC_EVERY);
    assert_eq!(super::models_wait(&Outcome::Unchanged(3), 0), SYNC_EVERY);
}
