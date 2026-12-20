#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A node follows its central's release, end to end over an in-process uplink, against a fake Mac upgrade job sharing
//! a directory with the node's container.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::clock::FakeClock;
use overlord_core::exec::FakeExec;
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};
use overlord_node_proto::{
    HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps, NodeUpgrade, NodeUpgradeState,
};

use super::{Follow, FollowConfig, Install, MARKER, Quiesce, Started, at_start, settle_start};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::Links;
use crate::node::run::serve;
use crate::node::session::{NodeSessions, NodeSessionsConfig};
use crate::node::uplink::{Dial, Probe, Uplink, UplinkConfig};
use crate::node::wire::Wire;
use crate::rpc::backend::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::upgrade::queue::UpgradeJob;

const A: &str = "10.1.0";
const B: &str = "10.2.0";

/// A central running `release`, with one node enrolled: the central's links, its db, and the node's identity.
fn central(release: &str) -> (Arc<Links>, Arc<Mutex<Db>>, Arc<NodeIdentity>) {
    let db = testdb();
    let code = issue(&db, "laptop", 100.0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        &db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "hub-instance",
        101.0,
    )
    .unwrap();
    let identity = NodeIdentity::new("http://central.test", node, &pkcs8).unwrap();
    let db = Arc::new(Mutex::new(db));
    let links = Links::of_release(
        Arc::new(FakeClock::new(1_000.0)),
        Arc::clone(&db),
        std::env::temp_dir().join(format!("overlord-test-follow-{}", std::process::id())),
        Arc::new(crate::node::channel::CentralKey::generate().unwrap()),
        release,
    )
    .unwrap();
    (links, db, Arc::new(identity))
}

/// Each dial is served by the central in-process.
#[derive(Debug)]
struct ToCentral {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
}

impl Dial for ToCentral {
    fn dial<'a>(&'a self, _url: &'a str) -> BoxFuture<'a, Wire> {
        let (node, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        Box::pin(async move { Ok::<_, Error>(node) })
    }
}

/// What the node says of itself: its release, and where its move stands.
struct NodeProbe {
    version: String,
    follow: Arc<Follow>,
}

impl std::fmt::Debug for NodeProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeProbe").finish_non_exhaustive()
    }
}

impl Probe for NodeProbe {
    fn hello(&self) -> HelloBody {
        HelloBody {
            majors: vec![MAJOR],
            caps: NodeCaps {
                nodes: 1,
                session_layer: 1,
                ask_approval: 1,
                exec: 1,
                session_move: 2,
                transcript_tail: 1,
                self_upgrade: 1,
                mesh_bridge: 0,
                exec_mode: 0,
            },
            host: HostFacts {
                os: "macos".to_owned(),
                arch: "aarch64".to_owned(),
                cpus: 8,
                memory_total_bytes: 1,
                disk_free_bytes: 1,
                tools: Vec::new(),
            },
            version: Some(self.version.clone()),
        }
    }

    fn load(&self) -> LoadBody {
        LoadBody {
            sessions: Vec::new(),
            load_average: 0.0,
            memory_free_bytes: 1,
            disk_free_bytes: 1,
            queue_len: 0,
            capabilities: Vec::new(),
            grants: Vec::new(),
            windows: Vec::new(),
            upgrade: self.follow.upgrade(),
            peers: Vec::new(),
            exec_mode: None,
        }
    }
}

/// One run of the node daemon on release `running`, linked to the central: it serves the central's frames until a
/// move asks for its restart, which ends the returned task with the release it restarts into.
struct NodeRun {
    follow: Arc<Follow>,
    quiesced: Arc<AtomicUsize>,
    clock: FakeClock,
    done: tokio::task::JoinHandle<String>,
}

fn run_node(
    running: &str,
    started: &Started,
    install: Install,
    marker: PathBuf,
    central: (&Arc<Links>, &Arc<Mutex<Db>>, &Arc<NodeIdentity>),
) -> NodeRun {
    let (links, db, identity) = central;
    let clock = FakeClock::new(2_000.0);
    let quiesced = Arc::new(AtomicUsize::new(0));
    let quiesce: Quiesce = {
        let quiesced = Arc::clone(&quiesced);
        Arc::new(move || {
            quiesced.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        })
    };
    let follow = Follow::new(
        FollowConfig {
            running: running.to_owned(),
            install,
            marker,
            supervised: true,
        },
        started,
        Arc::new(clock.clone()),
        quiesce,
    );
    let probe = Arc::new(NodeProbe {
        version: running.to_owned(),
        follow: Arc::clone(&follow),
    });
    let uplink = Uplink::connect(
        UplinkConfig::new("ws://central.test/node/v1/uplink"),
        Arc::clone(identity),
        Arc::new(ToCentral {
            links: Arc::clone(links),
            db: Arc::clone(db),
        }),
        Arc::<NodeProbe>::clone(&probe),
        Arc::new(clock.clone()),
    );
    let sender = uplink.sender();
    follow.set_announce({
        let sender = sender.clone();
        Arc::new(move || {
            let _ = sender.send(overlord_node_proto::Body::Load(probe.load()));
        })
    });
    let home = tempfile::tempdir().unwrap().keep();
    let node = NodeSessions::new(
        NodeSessionsConfig {
            backend: Arc::new(FakeHost::of(Arc::new(Mutex::new(FakeRpc::new())))),
            home: home.clone(),
            central: "http://central.test".to_owned(),
            uplink: Arc::new(sender),
            clock: Arc::new(clock.clone()),
            exec: Arc::new(FakeExec::new()),
            snapshots: home.join("snapshots"),
            sessions_root: home.join("sessions"),
            local: crate::node::local_approval::NodeLocal::with(
                std::sync::Arc::new(crate::node::local_approval::NoConfirm),
                &std::env::temp_dir(),
            ),
            vault: None,
            follow: Some(Arc::clone(&follow)),
            mesh_relay: None,
        },
        &Env::empty(),
    );
    let done = {
        let (follow, clock) = (Arc::clone(&follow), clock.clone());
        tokio::spawn(async move {
            let to: Arc<Mutex<Option<String>>> = Arc::default();
            let stop = {
                let to = Arc::clone(&to);
                async move {
                    *to.lock().unwrap() = Some(follow.restart_requested().await);
                }
            };
            serve(node, uplink, stop, &clock).await;
            to.lock().unwrap().clone().unwrap_or_default()
        })
    };
    NodeRun {
        follow,
        quiesced,
        clock,
        done,
    }
}

/// Wait, in real time, until `ready` holds: the node's tasks run beside the test.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..3_000 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// A node in a container on a Mac: its Mac's upgrade job shares `dir`.
fn container(dir: &Path) -> Install {
    Install::Container {
        job: UpgradeJob::MacNode {
            dir: dir.to_owned(),
        },
    }
}

/// The Mac's job: takes the request out of `<dir>/queue` as `overlord-mac-node follow` does and records `code`, on a
/// clock the test moves.
async fn mac_job(dir: PathBuf, clock: FakeClock, code: i32) -> String {
    let queued = dir.join("queue/request");
    loop {
        if let Ok(()) = std::fs::rename(&queued, dir.join("taken")) {
            break;
        }
        clock.advance(Duration::from_millis(500));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let request = std::fs::read_to_string(dir.join("taken")).unwrap();
    let now = overlord_core::Clock::now(&clock).ceil();
    std::fs::write(
        dir.join("last"),
        format!("{now:.0} {} {code}\n", request.trim()),
    )
    .unwrap();
    request
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_on_a_moves_to_the_central_s_b_restarts_into_it_and_links_again_on_b() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let marker = state.path().join(MARKER);
    let (links, db, identity) = central(B);

    let first = run_node(
        A,
        &Started::Fresh,
        container(dir.path()),
        marker.clone(),
        (&links, &db, &identity),
    );
    let job = tokio::spawn(mac_job(dir.path().to_owned(), first.clock.clone(), 0));
    let done = first.done;
    tokio::pin!(done);
    let to = loop {
        tokio::select! {
            to = &mut done => break to.unwrap(),
            () = tokio::time::sleep(Duration::from_millis(5)) => {
                first.clock.advance(Duration::from_secs(2));
            }
        }
    };
    assert_eq!(to, B);
    assert_eq!(job.await.unwrap(), format!("{B}\n"));
    assert_eq!(
        first.quiesced.load(Ordering::SeqCst),
        1,
        "the sessions stopped at their quiet point once"
    );
    let live = links.live();
    assert_eq!(live[0].version(), Some(A));
    assert!(
        !live[0].on_central_release,
        "a node on A takes no session of a central on B"
    );

    // The Mac replaces the container with B's image: it reads the marker, settles, and links again.
    let started = at_start(&marker, B, 3_000.0);
    assert_eq!(started, Started::Arrived { from: A.to_owned() });
    settle_start(&marker);
    assert!(!marker.exists());
    let second = run_node(
        B,
        &started,
        container(dir.path()),
        marker,
        (&links, &db, &identity),
    );
    until("the central sees the node on B", || {
        links
            .live()
            .first()
            .is_some_and(|n| n.version() == Some(B) && n.on_central_release)
    })
    .await;
    assert_eq!(
        second.follow.upgrade(),
        None,
        "on the central's release: nothing to move"
    );
    assert_eq!(links.take_upgrade_failures(), []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_install_nothing_upgrades_leaves_the_node_on_a_and_reports_the_failure_once() {
    let state = tempfile::tempdir().unwrap();
    let marker = state.path().join(MARKER);
    let (links, db, identity) = central(B);

    let run = run_node(
        A,
        &Started::Fresh,
        Install::Unmanaged {
            why: "a test install".to_owned(),
        },
        marker.clone(),
        (&links, &db, &identity),
    );
    let mut failures = Vec::new();
    until("the central hears of the failure", || {
        failures.extend(links.take_upgrade_failures());
        !failures.is_empty()
    })
    .await;
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].name, "laptop");
    assert_eq!(failures[0].running.as_deref(), Some(A));
    assert_eq!(failures[0].upgrade.version, B);
    assert_eq!(
        failures[0].upgrade.detail.as_deref(),
        Some("a test install")
    );
    assert!(!marker.exists());
    assert_eq!(
        run.quiesced.load(Ordering::SeqCst),
        0,
        "no session was stopped"
    );
    assert!(!run.done.is_finished(), "the node serves on");
    let reported = links.live()[0].upgrade().cloned().unwrap();
    assert_eq!(
        reported.state,
        NodeUpgradeState::Failed,
        "the node list shows it"
    );
    // Its loads keep saying so; the central tells it once.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(links.take_upgrade_failures(), []);
    assert!(!run.follow.moving(), "no retry on this connection");
}

#[test]
fn a_move_that_failed_in_the_last_run_is_not_tried_on_this_run_s_first_word_but_on_the_next() {
    let started = Started::Failed(NodeUpgrade {
        state: NodeUpgradeState::Failed,
        version: B.to_owned(),
        detail: Some("the job failed".to_owned()),
        at: 1.0,
    });
    let follow = Follow::new(
        FollowConfig {
            running: A.to_owned(),
            install: Install::Unmanaged {
                why: "a test install".to_owned(),
            },
            marker: PathBuf::from("/nonexistent/marker"),
            supervised: true,
        },
        &started,
        Arc::new(FakeClock::new(1.0)),
        Arc::new(|| Box::pin(async { Ok(()) })),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        follow.want(B);
        assert!(!follow.moving(), "the run's first word of B is skipped");
        assert_eq!(
            follow.upgrade().unwrap().at,
            1.0,
            "the failure stays reported"
        );
        follow.want(B);
        assert!(follow.moving(), "the next connection's word of B is tried");
    });
}

#[test]
fn the_apt_package_is_the_install_a_node_moves_by_when_dpkg_owns_it() {
    assert!(matches!(
        Install::of(Path::new("/usr/bin/overlord"), true),
        Install::Apt { .. }
    ));
    assert!(matches!(
        Install::of(Path::new("/usr/local/bin/overlord"), false),
        Install::Unmanaged { .. }
    ));
}

#[test]
fn a_marker_names_the_arrival_or_the_failure_of_the_last_move() {
    let state = tempfile::tempdir().unwrap();
    let marker = state.path().join(MARKER);
    assert_eq!(at_start(&marker, A, 1.0), Started::Fresh);
    super::write_marker(
        &marker,
        &super::Marker {
            from: A.to_owned(),
            to: B.to_owned(),
            at: 1.0,
            failed: None,
        },
    )
    .unwrap();
    assert_eq!(
        at_start(&marker, B, 10.0),
        Started::Arrived { from: A.to_owned() }
    );
    let Started::Failed(upgrade) = at_start(&marker, A, 30.0) else {
        panic!("A reports the failed move");
    };
    assert_eq!(
        (upgrade.state, upgrade.version.as_str(), upgrade.at),
        (NodeUpgradeState::Failed, B, 30.0)
    );
    assert_eq!(
        upgrade.detail.as_deref(),
        Some("the restart into 10.2.0 came back on 10.1.0")
    );
    super::write_marker(
        &marker,
        &super::Marker {
            from: A.to_owned(),
            to: B.to_owned(),
            at: 1.0,
            failed: Some("the job failed".to_owned()),
        },
    )
    .unwrap();
    let Started::Failed(upgrade) = at_start(&marker, A, 40.0) else {
        panic!("A reports the failed move");
    };
    assert_eq!(upgrade.detail.as_deref(), Some("the job failed"));
}

/// A follower on release `running`, installed as `install`, linked to no central: each state it reports counts one in
/// the returned counter.
fn lone(running: &str, install: Install) -> (Arc<Follow>, Arc<AtomicUsize>) {
    let follow = Follow::new(
        FollowConfig {
            running: running.to_owned(),
            install,
            marker: tempfile::tempdir().unwrap().keep().join(MARKER),
            supervised: true,
        },
        &Started::Fresh,
        Arc::new(FakeClock::new(1.0)),
        Arc::new(|| Box::pin(async { Ok(()) })),
    );
    let announced = Arc::new(AtomicUsize::new(0));
    follow.set_announce({
        let announced = Arc::clone(&announced);
        Arc::new(move || {
            announced.fetch_add(1, Ordering::SeqCst);
        })
    });
    (follow, announced)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_refuses_to_downgrade_reports_it_once_and_ignores_its_own_release() {
    let (follow, announced) = lone(
        B,
        Install::Unmanaged {
            why: "a test install".to_owned(),
        },
    );
    follow.want(B);
    assert_eq!(follow.upgrade(), None, "its own release: nothing to do");

    follow.want(A);
    let upgrade = follow.upgrade().unwrap();
    assert_eq!(
        (upgrade.state, upgrade.version.as_str()),
        (NodeUpgradeState::Failed, A)
    );
    assert_eq!(
        upgrade.detail.unwrap(),
        format!(
            "refuses to downgrade from {B} to {A}: a node follows its central only to a newer release; to downgrade, reinstall overlord {A} by hand"
        )
    );
    assert!(!follow.moving());
    follow.want(A);
    assert_eq!(
        announced.load(Ordering::SeqCst),
        1,
        "the refusal is announced once"
    );
}

/// A node in a container on a Mac of release `running`, its Mac's upgrade job sharing `dir`, on a clock the test moves.
fn in_container(running: &str, dir: &Path) -> (Arc<Follow>, FakeClock, PathBuf) {
    let clock = FakeClock::new(100.0);
    let marker = tempfile::tempdir().unwrap().keep().join(MARKER);
    let follow = Follow::new(
        FollowConfig {
            running: running.to_owned(),
            install: container(dir),
            marker: marker.clone(),
            supervised: true,
        },
        &Started::Fresh,
        Arc::new(clock.clone()),
        Arc::new(|| Box::pin(async { Ok(()) })),
    );
    (follow, clock, marker)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_debian_node_refuses_to_downgrade_before_handing_anything_to_the_apt_unit() {
    let dir = tempfile::tempdir().unwrap();
    let (follow, _) = lone(
        B,
        Install::Apt {
            job: UpgradeJob::Apt {
                dir: dir.path().to_owned(),
            },
        },
    );
    follow.want(A);
    let detail = follow.upgrade().unwrap().detail.unwrap();
    assert!(
        detail.contains(&format!("`sudo apt-get install overlord={A}`")),
        "{detail}"
    );
    assert!(!follow.moving());
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "no request was handed to the apt unit"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_in_a_container_hands_the_centrals_release_to_its_macs_job_and_restarts_into_it() {
    let dir = tempfile::tempdir().unwrap();
    let (follow, clock, marker) = in_container(A, dir.path());

    follow.want(B);
    let job = tokio::spawn(mac_job(dir.path().to_owned(), clock.clone(), 0));
    let restart = tokio::spawn({
        let follow = Arc::clone(&follow);
        async move { follow.restart_requested().await }
    });
    while !restart.is_finished() {
        clock.advance(Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    assert_eq!(job.await.unwrap(), format!("{B}\n"));
    assert_eq!(restart.await.unwrap(), B);
    let left: serde_json::Value = serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
    assert_eq!(
        (left["from"].as_str(), left["to"].as_str()),
        (Some(A), Some(B))
    );
    assert!(left.get("failed").is_none(), "{left}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_run_of_the_macs_job_is_left_in_the_marker_for_the_restart_on_the_old_release() {
    let dir = tempfile::tempdir().unwrap();
    let (follow, clock, marker) = in_container(A, dir.path());

    follow.want(B);
    let job = tokio::spawn(mac_job(dir.path().to_owned(), clock.clone(), 5));
    let restart = tokio::spawn({
        let follow = Arc::clone(&follow);
        async move { follow.restart_requested().await }
    });
    while !restart.is_finished() {
        clock.advance(Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    job.await.unwrap();
    let left: serde_json::Value = serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
    let failed = left["failed"].as_str().unwrap();
    assert!(
        failed.contains("the upgrade job on the Mac failed (exit 5)"),
        "{failed}"
    );
    let Started::Failed(upgrade) = at_start(&marker, A, 200.0) else {
        panic!("the restart on {A} reads the failure");
    };
    assert_eq!(upgrade.version, B);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_in_a_container_names_the_macs_commands_when_it_refuses_to_downgrade() {
    let dir = tempfile::tempdir().unwrap();
    let (follow, _, _) = in_container(B, dir.path());
    follow.want(A);
    let detail = follow.upgrade().unwrap().detail.unwrap();
    assert!(
        detail.contains(&format!("`overlord-mac-node upgrade v{A}` on the Mac")),
        "{detail}"
    );
    assert!(!dir.path().join("queue/request").exists());
}
